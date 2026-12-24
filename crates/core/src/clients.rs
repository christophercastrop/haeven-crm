use std::collections::BTreeMap;

use base64::Engine;
use chrono::Duration;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::catalog::{CONSENT_TEXT_VERSION, TRAIT_MAX_CHARS, TRAITS};
use crate::db::{audit, iso, parse_iso};
use crate::photos::{PhotoRow, remove_files};
use crate::visits::{Visit, last_cut_of, visits_of};
use crate::{Actor, Error, Result, Store};

pub type Traits = BTreeMap<String, Vec<String>>;

const NO_CLIENT: Error = Error::NotFound("No se encuentra esa ficha.");

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClientInput {
    pub first_name: String,
    #[serde(default)]
    pub last_name: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    /// Ya venía antes de estrenar la app: no es su «primera vez». Sin indicar, no cambia.
    #[serde(default)]
    pub known_before: Option<bool>,
}

#[derive(Debug, Default, Clone, Copy, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Consents {
    pub profile: bool,
    pub photos: bool,
    pub contact: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConsentKind {
    Profile,
    Photos,
    Contact,
}

impl ConsentKind {
    fn as_str(self) -> &'static str {
        match self {
            ConsentKind::Profile => "profile",
            ConsentKind::Photos => "photos",
            ConsentKind::Contact => "contact",
        }
    }
    fn column(self) -> &'static str {
        match self {
            ConsentKind::Profile => "consent_profile_at",
            ConsentKind::Photos => "consent_photos_at",
            ConsentKind::Contact => "consent_contact_at",
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ConsentOutcome {
    Granted,
    /// Retirado y datos borrados.
    Withdrawn,
    /// Pedido por un barbero: congelado hasta que el responsable lo ejecute.
    Requested,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientRow {
    pub id: i64,
    pub first_name: String,
    pub last_name: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub notes: Option<String>,
    pub known_before: bool,
    /// Permisos utilizables ahora: concedidos y sin retirada pendiente.
    pub consents: Consents,
    /// Retiradas pendientes de que las ejecute el responsable.
    pub withdrawals: Consents,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientSummary {
    pub id: i64,
    pub first_name: String,
    pub last_name: Option<String>,
    pub phone: Option<String>,
    pub last_visit: Option<String>,
    pub visit_count: i64,
    pub pending_withdrawal: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientView {
    pub client: ClientRow,
    pub traits: Traits,
    pub visits: Vec<Visit>,
    pub photos: Vec<PhotoRow>,
    pub visit_count: i64,
    pub days_since_last_visit: Option<i64>,
    pub avg_interval_days: Option<i64>,
    /// Último corte o barba, aunque después haya venido a otra cosa.
    pub last_cut: Option<Visit>,
    pub pending_topic: Option<String>,
    /// Primera cita de hoy sin cerrar: registrar la visita sin ella la dejaría abierta.
    pub open_appointment: Option<OpenAppointment>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenAppointment {
    pub id: i64,
    pub starts_at: String,
    pub service_id: Option<i64>,
    pub barber_id: Option<i64>,
}

fn text(v: &Option<String>, max: usize, what: &str) -> Result<Option<String>> {
    match v.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(s) if s.chars().count() > max => Err(Error::Invalid(format!(
            "{what}: como máximo {max} caracteres."
        ))),
        Some(s) => Ok(Some(s.to_owned())),
    }
}
pub(crate) fn clean_text(v: &Option<String>, max: usize, what: &str) -> Result<Option<String>> {
    text(v, max, what)
}

/// Minúsculas, sin tildes y con espacios simples: «  José  MUÑOZ » → «jose munoz».
pub fn fold_name(s: &str) -> String {
    let folded: String = s
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        // Tildes escritas como carácter combinante (habitual en textos copiados de macOS).
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

struct CleanClient {
    first_name: String,
    last_name: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    notes: Option<String>,
    search_name: String,
}

fn clean(input: &ClientInput) -> Result<CleanClient> {
    let first_name = text(&Some(input.first_name.clone()), 60, "Nombre")?
        .ok_or_else(|| Error::invalid("Escribe el nombre del cliente."))?;
    let last_name = text(&input.last_name, 80, "Apellidos")?;
    let phone = text(&input.phone, 30, "Teléfono")?;
    if let Some(p) = &phone {
        let digits = p.chars().filter(char::is_ascii_digit).count();
        if digits < 6
            || !p
                .chars()
                .all(|c| c.is_ascii_digit() || " +-().".contains(c))
        {
            return Err(Error::invalid(
                "El teléfono solo puede llevar números, espacios y +.",
            ));
        }
    }
    let email = text(&input.email, 120, "Email")?;
    if let Some(e) = &email {
        let ok = e
            .split_once('@')
            .is_some_and(|(a, b)| !a.is_empty() && b.contains('.') && !b.contains('@'))
            && !e.contains(char::is_whitespace);
        if !ok {
            return Err(Error::invalid(
                "El email no parece correcto. Ejemplo: nombre@correo.com",
            ));
        }
    }
    let search_name = fold_name(&format!(
        "{first_name} {}",
        last_name.as_deref().unwrap_or("")
    ));
    Ok(CleanClient {
        first_name,
        last_name,
        phone,
        email,
        notes: text(&input.notes, 500, "Notas")?,
        search_name,
    })
}

const CLIENT_COLS: &str = "c.id, c.first_name, c.last_name, c.phone, c.email, c.notes,
    c.consent_profile_at IS NOT NULL, c.consent_photos_at IS NOT NULL, c.consent_contact_at IS NOT NULL,
    EXISTS (SELECT 1 FROM consent_withdrawals w WHERE w.client_id = c.id AND w.kind = 'profile'),
    EXISTS (SELECT 1 FROM consent_withdrawals w WHERE w.client_id = c.id AND w.kind = 'photos'),
    EXISTS (SELECT 1 FROM consent_withdrawals w WHERE w.client_id = c.id AND w.kind = 'contact'),
    c.created_at, c.known_before";

pub(crate) fn get_client(conn: &Connection, id: i64) -> Result<Option<ClientRow>> {
    Ok(conn
        .query_row(
            &format!("SELECT {CLIENT_COLS} FROM clients c WHERE c.id = ?"),
            [id],
            |r| {
                let w = Consents {
                    profile: r.get(9)?,
                    photos: r.get(10)?,
                    contact: r.get(11)?,
                };
                Ok(ClientRow {
                    id: r.get(0)?,
                    first_name: r.get(1)?,
                    last_name: r.get(2)?,
                    phone: r.get(3)?,
                    email: r.get(4)?,
                    notes: r.get(5)?,
                    consents: Consents {
                        profile: r.get::<_, bool>(6)? && !w.profile,
                        photos: r.get::<_, bool>(7)? && !w.photos,
                        contact: r.get::<_, bool>(8)? && !w.contact,
                    },
                    withdrawals: w,
                    created_at: r.get(12)?,
                    known_before: r.get(13)?,
                })
            },
        )
        .optional()?)
}

pub(crate) fn traits_of(conn: &Connection, id: i64) -> Result<Traits> {
    let mut st = conn
        .prepare_cached("SELECT key, value FROM client_traits WHERE client_id = ? ORDER BY id")?;
    let mut out = Traits::new();
    for row in st.query_map([id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (k, v) = row?;
        out.entry(k).or_default().push(v);
    }
    Ok(out)
}

/// Sustituye los valores de las preferencias recibidas; las demás no se tocan.
pub(crate) fn save_traits(tx: &Transaction, client: &ClientRow, traits: &Traits) -> Result<()> {
    if traits.is_empty() {
        return Ok(());
    }
    if !client.consents.profile {
        return Err(Error::Consent(
            "El cliente no ha dado permiso para guardar sus preferencias.",
        ));
    }
    for (key, values) in traits {
        let def = TRAITS
            .iter()
            .find(|t| t.key == key)
            .ok_or_else(|| Error::invalid("Esa preferencia no existe."))?;
        let mut clean: Vec<&str> = Vec::new();
        for v in values.iter().map(|v| v.trim()).filter(|v| !v.is_empty()) {
            if v.chars().count() > TRAIT_MAX_CHARS {
                return Err(Error::Invalid(format!(
                    "{}: como máximo {TRAIT_MAX_CHARS} caracteres.",
                    def.label
                )));
            }
            if !def.free_text && !def.options.contains(&v) {
                return Err(Error::Invalid(format!(
                    "{}: valor no permitido.",
                    def.label
                )));
            }
            if !clean.contains(&v) {
                clean.push(v);
            }
        }
        if clean.len() > if def.multi { 20 } else { 1 } {
            return Err(Error::Invalid(format!(
                "{}: demasiados valores.",
                def.label
            )));
        }
        tx.execute(
            "DELETE FROM client_traits WHERE client_id = ? AND key = ?",
            params![client.id, key],
        )?;
        for v in clean {
            tx.execute(
                "INSERT INTO client_traits (client_id, key, value) VALUES (?,?,?)",
                params![client.id, key, v],
            )?;
        }
    }
    Ok(())
}

impl Store {
    /// Un barbero (quizá temporal) solo alcanza fichas con relación de trabajo actual: cita hoy, alta suya
    /// o visita suya en las últimas 24 h. Así no puede recorrer la base de clientes.
    /// Las citas creadas por barberos no dan acceso a nadie: si lo dieran, uno solo (o dos turnándose) podría
    /// renovárselo sin fin.
    pub(crate) fn can_access(&self, actor: &Actor, client_id: i64) -> Result<bool> {
        if actor.is_owner() {
            return Ok(true);
        }
        let (from, to) = self.day_range(self.today())?;
        let since = iso(self.now() - Duration::hours(24));
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM appointments WHERE client_id = ?1 AND status <> 'cancelled' AND starts_at >= ?2 AND starts_at < ?3
                                    AND (created_by IS NULL OR created_by IN (SELECT id FROM users WHERE role = 'owner')))
                 OR EXISTS (SELECT 1 FROM clients WHERE id = ?1 AND created_by = ?4 AND created_at >= ?5)
                 OR EXISTS (SELECT 1 FROM visits v JOIN appointments a ON a.id = v.appointment_id
                             WHERE v.client_id = ?1 AND v.created_by = ?4 AND v.created_at >= ?5
                               AND (a.created_by IS NULL OR a.created_by IN (SELECT id FROM users WHERE role = 'owner')))",
            params![client_id, from, to, actor.id, since],
            |r| r.get(0),
        )?)
    }

    /// Única puerta de entrada a una ficha. Todo lo que lea o escriba datos de un cliente pasa por aquí.
    pub(crate) fn accessible(&self, actor: &Actor, client_id: i64) -> Result<ClientRow> {
        match get_client(&self.conn, client_id)? {
            Some(c) if self.can_access(actor, client_id)? => Ok(c),
            _ => Err(NO_CLIENT),
        }
    }

    pub fn search_clients(&self, actor: &Actor, q: &str) -> Result<Vec<ClientSummary>> {
        actor.require_owner()?;
        let esc = |s: &str| {
            s.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        };
        let name = format!("%{}%", esc(&fold_name(q)));
        let raw = format!("%{}%", esc(q.trim()));
        let mut st = self.conn.prepare(
            "SELECT c.id, c.first_name, c.last_name, c.phone,
                    (SELECT max(visited_at) FROM visits v WHERE v.client_id = c.id) AS last,
                    (SELECT count(*) FROM visits v WHERE v.client_id = c.id),
                    EXISTS (SELECT 1 FROM consent_withdrawals w WHERE w.client_id = c.id) AS pend
             FROM clients c
             WHERE c.search_name LIKE ?1 ESCAPE '\\' OR replace(c.phone, ' ', '') LIKE replace(?2, ' ', '') ESCAPE '\\' OR c.email LIKE ?2 ESCAPE '\\'
             ORDER BY pend DESC, last IS NULL, last DESC, c.search_name LIMIT 50",
        )?;
        let rows = st.query_map([name, raw], |r| {
            Ok(ClientSummary {
                id: r.get(0)?,
                first_name: r.get(1)?,
                last_name: r.get(2)?,
                phone: r.get(3)?,
                last_visit: r.get(4)?,
                visit_count: r.get(5)?,
                pending_withdrawal: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn create_client(
        &mut self,
        actor: &Actor,
        input: &ClientInput,
        consents: Consents,
    ) -> Result<i64> {
        let c = clean(input)?;
        if c.notes.is_some() && !consents.profile {
            return Err(Error::Consent(
                "Para guardar notas hace falta el permiso de ficha.",
            ));
        }
        let now = self.now_iso();
        let at = |on: bool| on.then(|| now.clone());
        let any = consents.profile || consents.photos || consents.contact;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO clients (first_name, last_name, phone, email, notes, search_name, consent_profile_at, consent_photos_at,
                                  consent_contact_at, consent_text_version, created_by, created_at, updated_at, known_before)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?12,?13)",
            params![
                c.first_name, c.last_name, c.phone, c.email, c.notes, c.search_name,
                at(consents.profile), at(consents.photos), at(consents.contact),
                any.then_some(CONSENT_TEXT_VERSION), actor.id, now, input.known_before.unwrap_or(false)
            ],
        )?;
        let id = tx.last_insert_rowid();
        audit(
            &tx,
            &now,
            Some(actor.id),
            "client_create",
            "client",
            Some(id),
        )?;
        tx.commit()?;
        Ok(id)
    }

    pub fn client_view(&self, actor: &Actor, id: i64) -> Result<ClientView> {
        let client = self.accessible(actor, id)?;
        audit(
            &self.conn,
            &self.now_iso(),
            Some(actor.id),
            "client_view",
            "client",
            Some(id),
        )?;
        let (n, first, last): (i64, Option<String>, Option<String>) = self.conn.query_row(
            "SELECT count(*), min(visited_at), max(visited_at) FROM visits WHERE client_id = ?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let day = |s: &str| -> Result<_> { Ok(parse_iso(s)?.with_timezone(&self.tz).date_naive()) };
        let days_since_last_visit = last
            .as_deref()
            .map(|l| Ok::<_, Error>((self.today() - day(l)?).num_days()))
            .transpose()?;
        let avg_interval_days = match (first.as_deref(), last.as_deref()) {
            (Some(f), Some(l)) if n >= 2 => {
                Some(((day(l)? - day(f)?).num_days() as f64 / (n - 1) as f64).round() as i64)
            }
            _ => None,
        };
        let (from, to) = self.day_range(self.today())?;
        let open_appointment = self
            .conn
            .query_row(
                "SELECT id, starts_at, service_id, barber_id FROM appointments
                 WHERE client_id = ? AND status = 'booked' AND starts_at >= ? AND starts_at < ? ORDER BY starts_at LIMIT 1",
                params![id, from, to],
                |r| Ok(OpenAppointment { id: r.get(0)?, starts_at: r.get(1)?, service_id: r.get(2)?, barber_id: r.get(3)? }),
            )
            .optional()?;
        let pending_topic = self
            .conn
            .query_row(
                "SELECT next_topic FROM visits WHERE client_id = ? AND next_topic IS NOT NULL AND topic_done_at IS NULL
                 ORDER BY visited_at DESC, id DESC LIMIT 1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(ClientView {
            open_appointment,
            pending_topic,
            last_cut: last_cut_of(&self.conn, id, actor, self.now())?,
            traits: traits_of(&self.conn, id)?,
            visits: visits_of(&self.conn, id, actor, 30, self.now())?,
            photos: self.photos_of(id)?,
            visit_count: n,
            days_since_last_visit,
            avg_interval_days,
            client,
        })
    }

    pub fn update_client(&mut self, actor: &Actor, id: i64, input: &ClientInput) -> Result<()> {
        let current = self.accessible(actor, id)?;
        let c = clean(input)?;
        if c.notes.is_some() && c.notes != current.notes && !current.consents.profile {
            return Err(Error::Consent(
                "Para guardar notas hace falta el permiso de ficha.",
            ));
        }
        let now = self.now_iso();
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE clients SET first_name=?, last_name=?, phone=?, email=?, notes=?, search_name=?, updated_at=?,
                                known_before=coalesce(?, known_before) WHERE id=?",
            params![c.first_name, c.last_name, c.phone, c.email, c.notes, c.search_name, now, input.known_before, id],
        )?;
        audit(
            &tx,
            &now,
            Some(actor.id),
            "client_update",
            "client",
            Some(id),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn update_traits(&mut self, actor: &Actor, id: i64, traits: &Traits) -> Result<Traits> {
        let client = self.accessible(actor, id)?;
        let now = self.now_iso();
        let tx = self.conn.transaction()?;
        save_traits(&tx, &client, traits)?;
        audit(
            &tx,
            &now,
            Some(actor.id),
            "traits_update",
            "client",
            Some(id),
        )?;
        tx.commit()?;
        traits_of(&self.conn, id)
    }

    /// «Ya lo hemos hablado»: los temas apuntados dejan de salir en el resumen.
    pub fn finish_topics(&mut self, actor: &Actor, id: i64) -> Result<()> {
        self.accessible(actor, id)?;
        let now = self.now_iso();
        let tx = self.conn.transaction()?;
        tx.execute("UPDATE visits SET topic_done_at = ? WHERE client_id = ? AND next_topic IS NOT NULL AND topic_done_at IS NULL", params![now, id])?;
        audit(&tx, &now, Some(actor.id), "topic_done", "client", Some(id))?;
        tx.commit()?;
        Ok(())
    }

    /// Conceder o retirar un permiso. Retirarlo borra datos sin vuelta atrás, así que solo lo ejecuta el
    /// responsable; un barbero deja la petición anotada y el dato queda congelado mientras tanto.
    pub fn set_consent(
        &mut self,
        actor: &Actor,
        id: i64,
        kind: ConsentKind,
        granted: bool,
    ) -> Result<ConsentOutcome> {
        self.accessible(actor, id)?;
        let now = self.now_iso();
        let mut files = Vec::new();
        let tx = self.conn.transaction()?;
        let pending: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM consent_withdrawals WHERE client_id = ? AND kind = ?)",
            params![id, kind.as_str()],
            |r| r.get(0),
        )?;
        let outcome = if granted {
            if pending && !actor.is_owner() {
                return Err(Error::Forbidden(
                    "Hay una retirada pendiente. Solo el responsable puede cambiarla.".into(),
                ));
            }
            tx.execute(
                "DELETE FROM consent_withdrawals WHERE client_id = ? AND kind = ?",
                params![id, kind.as_str()],
            )?;
            let col = kind.column();
            tx.execute(
                &format!("UPDATE clients SET {col} = coalesce({col}, ?1), consent_text_version = ?2, updated_at = ?1 WHERE id = ?3"),
                params![now, CONSENT_TEXT_VERSION, id],
            )?;
            ConsentOutcome::Granted
        } else if !actor.is_owner() {
            tx.execute(
                "INSERT INTO consent_withdrawals (client_id, kind, requested_by, requested_at) VALUES (?,?,?,?) ON CONFLICT DO NOTHING",
                params![id, kind.as_str(), actor.id, now],
            )?;
            ConsentOutcome::Requested
        } else {
            tx.execute(
                "DELETE FROM consent_withdrawals WHERE client_id = ? AND kind = ?",
                params![id, kind.as_str()],
            )?;
            tx.execute(
                &format!(
                    "UPDATE clients SET {} = NULL, updated_at = ? WHERE id = ?",
                    kind.column()
                ),
                params![now, id],
            )?;
            match kind {
                ConsentKind::Profile => {
                    tx.execute("DELETE FROM client_traits WHERE client_id = ?", [id])?;
                    tx.execute("UPDATE clients SET notes = NULL WHERE id = ?", [id])?;
                    tx.execute(
                        "UPDATE visits SET next_topic = NULL WHERE client_id = ?",
                        [id],
                    )?;
                }
                ConsentKind::Photos => {
                    files = photo_files(&tx, id)?;
                    tx.execute("DELETE FROM photos WHERE client_id = ?", [id])?;
                }
                ConsentKind::Contact => {}
            }
            ConsentOutcome::Withdrawn
        };
        let action = match outcome {
            ConsentOutcome::Granted => format!("consent_grant_{}", kind.as_str()),
            ConsentOutcome::Withdrawn => format!("consent_withdraw_{}", kind.as_str()),
            ConsentOutcome::Requested => format!("consent_withdraw_requested_{}", kind.as_str()),
        };
        audit(&tx, &now, Some(actor.id), &action, "client", Some(id))?;
        tx.commit()?;
        // Después de confirmar: si algo falla aquí, el barrido del arranque recoge los archivos sueltos.
        remove_files(&self.data_dir, &files);
        Ok(outcome)
    }

    /// Derecho de acceso: todo lo que se guarda del cliente, fotos incluidas.
    pub fn export_client(&self, actor: &Actor, id: i64) -> Result<serde_json::Value> {
        actor.require_owner()?;
        let client = self.accessible(actor, id)?;
        let consents = self.conn.query_row(
            "SELECT consent_profile_at, consent_photos_at, consent_contact_at, consent_text_version FROM clients WHERE id = ?",
            [id],
            |r| {
                Ok(serde_json::json!({
                    "profile": r.get::<_, Option<String>>(0)?, "photos": r.get::<_, Option<String>>(1)?,
                    "contact": r.get::<_, Option<String>>(2)?, "textVersion": r.get::<_, Option<String>>(3)?,
                }))
            },
        )?;
        let mut st = self.conn.prepare("SELECT starts_at, status, source, notes FROM appointments WHERE client_id = ? ORDER BY starts_at")?;
        let appointments = st
            .query_map([id], |r| {
                Ok(serde_json::json!({
                    "startsAt": r.get::<_, String>(0)?, "status": r.get::<_, String>(1)?,
                    "source": r.get::<_, String>(2)?, "notes": r.get::<_, Option<String>>(3)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut photos = Vec::new();
        for p in self.photos_of(id)? {
            let bytes = self.read_photo(actor, p.id, false)?;
            photos.push(serde_json::json!({ "createdAt": p.created_at, "jpegBase64": base64::engine::general_purpose::STANDARD.encode(bytes) }));
        }
        audit(
            &self.conn,
            &self.now_iso(),
            Some(actor.id),
            "client_export",
            "client",
            Some(id),
        )?;
        Ok(serde_json::json!({
            "exportedAt": self.now_iso(), "client": client, "consentDates": consents, "preferences": traits_of(&self.conn, id)?,
            "appointments": appointments, "visits": visits_of(&self.conn, id, actor, i64::MAX, self.now())?, "photos": photos,
        }))
    }

    /// Derecho de supresión. Las copias cifradas lo conservan hasta que caducan (30 días).
    pub fn delete_client(&mut self, actor: &Actor, id: i64) -> Result<()> {
        actor.require_owner()?;
        self.accessible(actor, id)?;
        let now = self.now_iso();
        let tx = self.conn.transaction()?;
        let files = photo_files(&tx, id)?;
        tx.execute("DELETE FROM clients WHERE id = ?", [id])?;
        audit(
            &tx,
            &now,
            Some(actor.id),
            "client_delete",
            "client",
            Some(id),
        )?;
        tx.commit()?;
        remove_files(&self.data_dir, &files);
        Ok(())
    }
}

fn photo_files(conn: &Connection, client_id: i64) -> Result<Vec<String>> {
    let mut st = conn.prepare("SELECT file_name FROM photos WHERE client_id = ?")?;
    Ok(st
        .query_map([client_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}
