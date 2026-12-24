use chrono::{Duration, NaiveDate};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::catalog::{PAYMENT_METHODS, ServiceInput};
use crate::clients::{Traits, clean_text, save_traits};
use crate::db::{audit, iso, parse_iso};
use crate::{Actor, Error, Result, Store};

const NO_APPOINTMENT: Error = Error::NotFound("No se encuentra esa cita.");

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Service {
    pub id: i64,
    pub category: String,
    pub name: String,
    pub duration_min: Option<i64>,
    pub price_cents: i64,
    pub sessions: i64,
    pub active: bool,
    /// Veces usado en los últimos 90 días, para ofrecer primero lo habitual.
    pub uses: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServicePatch {
    pub price_eur: Option<f64>,
    pub active: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VisitService {
    pub id: i64,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_cents: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Visit {
    pub id: i64,
    pub visited_at: String,
    pub barber_name: String,
    /// Ausente si quien mira es un barbero y la visita no es suya.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_method: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_cents: Option<i64>,
    pub cut_notes: Option<String>,
    pub next_topic: Option<String>,
    pub services: Vec<VisitService>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisitInput {
    pub request_id: String,
    pub service_ids: Vec<i64>,
    pub payment_method: String,
    #[serde(default)]
    pub barber_id: Option<i64>,
    #[serde(default)]
    pub appointment_id: Option<i64>,
    /// Importe final cuando no coincide con la suma de servicios.
    #[serde(default)]
    pub total_eur: Option<f64>,
    #[serde(default)]
    pub cut_notes: Option<String>,
    #[serde(default)]
    pub next_topic: Option<String>,
    #[serde(default)]
    pub traits: Traits,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Appointment {
    pub id: i64,
    pub starts_at: String,
    pub status: String,
    pub source: String,
    pub client_id: Option<i64>,
    pub name: String,
    pub service_id: Option<i64>,
    pub service_name: Option<String>,
    pub duration_min: Option<i64>,
    pub barber_name: Option<String>,
    pub is_new: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppointmentInput {
    pub client_id: i64,
    pub starts_at: String,
    #[serde(default)]
    pub service_id: Option<i64>,
    #[serde(default)]
    pub barber_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppointmentStatus {
    Booked,
    Cancelled,
    NoShow,
}

fn cents(eur: f64) -> Result<i64> {
    if !eur.is_finite() || !(0.0..=10_000.0).contains(&eur) {
        return Err(Error::invalid("El importe debe estar entre 0 y 10.000 €."));
    }
    Ok((eur * 100.0).round() as i64)
}

pub(crate) fn visits_of(conn: &Connection, client_id: i64, actor: &Actor, limit: i64) -> Result<Vec<Visit>> {
    let mut st = conn.prepare(
        "SELECT v.id, v.visited_at, u.name, v.payment_method, v.total_cents, v.cut_notes, v.next_topic, v.barber_id
         FROM visits v JOIN users u ON u.id = v.barber_id WHERE v.client_id = ? ORDER BY v.visited_at DESC, v.id DESC LIMIT ?",
    )?;
    let mut svc = conn.prepare(
        "SELECT s.id, s.name, vs.price_cents FROM visit_services vs JOIN services s ON s.id = vs.service_id WHERE vs.visit_id = ? ORDER BY s.id",
    )?;
    let mut out = Vec::new();
    let mut rows = st.query(params![client_id, limit])?;
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        let money = actor.is_owner() || r.get::<_, i64>(7)? == actor.id;
        out.push(Visit {
            id,
            visited_at: r.get(1)?,
            barber_name: r.get(2)?,
            payment_method: if money { Some(r.get(3)?) } else { None },
            total_cents: if money { Some(r.get(4)?) } else { None },
            cut_notes: r.get(5)?,
            next_topic: r.get(6)?,
            services: svc
                .query_map([id], |s| {
                    Ok(VisitService { id: s.get(0)?, name: s.get(1)?, price_cents: if money { Some(s.get(2)?) } else { None } })
                })?
                .collect::<rusqlite::Result<_>>()?,
        });
    }
    Ok(out)
}

impl Store {
    // ---- Servicios ----

    pub fn services(&self, include_inactive: bool) -> Result<Vec<Service>> {
        let since = iso(self.now() - Duration::days(90));
        let mut st = self.conn.prepare(
            "SELECT s.id, s.category, s.name, s.duration_min, s.price_cents, s.sessions, s.active,
                    (SELECT count(*) FROM visit_services vs JOIN visits v ON v.id = vs.visit_id WHERE vs.service_id = s.id AND v.visited_at >= ?1)
             FROM services s WHERE s.active = 1 OR ?2 ORDER BY s.id",
        )?;
        let rows = st.query_map(params![since, include_inactive], |r| {
            Ok(Service {
                id: r.get(0)?,
                category: r.get(1)?,
                name: r.get(2)?,
                duration_min: r.get(3)?,
                price_cents: r.get(4)?,
                sessions: r.get(5)?,
                active: r.get(6)?,
                uses: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Añade o actualiza servicios por categoría + nombre. No borra ni oculta los que no vienen.
    pub fn import_services(&mut self, actor: &Actor, list: &[ServiceInput]) -> Result<usize> {
        actor.require_owner()?;
        if list.is_empty() || list.len() > 500 {
            return Err(Error::invalid("El catálogo debe tener entre 1 y 500 servicios."));
        }
        let now = self.now_iso();
        let tx = self.conn.transaction()?;
        for s in list {
            let (cat, name) = (s.category.trim(), s.name.trim());
            if cat.is_empty() || name.is_empty() || cat.chars().count() > 60 || name.chars().count() > 80 {
                return Err(Error::invalid("Cada servicio necesita categoría y nombre."));
            }
            if s.sessions < 1 || s.duration_min.is_some_and(|m| !(0..=600).contains(&m)) {
                return Err(Error::Invalid(format!("Revisa la duración o las sesiones de «{name}».")));
            }
            tx.execute(
                "INSERT INTO services (category, name, duration_min, price_cents, sessions) VALUES (?,?,?,?,?)
                 ON CONFLICT (category, name) DO UPDATE SET duration_min = excluded.duration_min, price_cents = excluded.price_cents,
                   sessions = excluded.sessions, active = 1",
                params![cat, name, s.duration_min, cents(s.price_eur)?, s.sessions],
            )?;
        }
        audit(&tx, &now, Some(actor.id), "services_import", "service", None)?;
        tx.commit()?;
        Ok(list.len())
    }

    pub fn update_service(&mut self, actor: &Actor, id: i64, patch: &ServicePatch) -> Result<()> {
        actor.require_owner()?;
        let price = patch.price_eur.map(cents).transpose()?;
        let n = self.conn.execute(
            "UPDATE services SET price_cents = coalesce(?1, price_cents), active = coalesce(?2, active) WHERE id = ?3",
            params![price, patch.active, id],
        )?;
        if n == 0 {
            return Err(Error::NotFound("No se encuentra ese servicio."));
        }
        audit(&self.conn, &self.now_iso(), Some(actor.id), "service_update", "service", Some(id))
    }

    // ---- Agenda ----

    pub fn agenda(&self, actor: &Actor, day: NaiveDate) -> Result<Vec<Appointment>> {
        if !actor.is_owner() && day != self.today() {
            return Err(Error::Forbidden("Solo puedes ver la agenda de hoy.".into()));
        }
        let (from, to) = self.day_range(day)?;
        let mut st = self.conn.prepare(
            "SELECT a.id, a.starts_at, a.status, a.source, a.client_id,
                    coalesce(trim(c.first_name || ' ' || coalesce(c.last_name, '')), a.guest_name),
                    s.id, s.name, s.duration_min, u.name,
                    a.client_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM visits v WHERE v.client_id = a.client_id)
             FROM appointments a
             LEFT JOIN clients c ON c.id = a.client_id LEFT JOIN services s ON s.id = a.service_id LEFT JOIN users u ON u.id = a.barber_id
             WHERE a.starts_at >= ? AND a.starts_at < ? ORDER BY a.starts_at, a.id",
        )?;
        let rows = st.query_map([from, to], |r| {
            Ok(Appointment {
                id: r.get(0)?,
                starts_at: r.get(1)?,
                status: r.get(2)?,
                source: r.get(3)?,
                client_id: r.get(4)?,
                name: r.get(5)?,
                service_id: r.get(6)?,
                service_name: r.get(7)?,
                duration_min: r.get(8)?,
                barber_name: r.get(9)?,
                is_new: r.get(10)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn create_appointment(&mut self, actor: &Actor, input: &AppointmentInput) -> Result<i64> {
        // Una cita de hoy abre la ficha al equipo: un barbero solo puede citar a quien YA puede ver.
        self.accessible(actor, input.client_id)?;
        let starts = iso(parse_iso(&input.starts_at)?);
        // Con citas futuras un barbero podría renovarse el acceso indefinidamente.
        let (from, to) = self.day_range(self.today())?;
        if !actor.is_owner() && !(from <= starts && starts < to) {
            return Err(Error::Forbidden("Solo puedes apuntar citas de hoy. Las demás las crea el responsable.".into()));
        }
        let barber = if actor.is_owner() { input.barber_id.unwrap_or(actor.id) } else { actor.id };
        self.check_barber(barber)?;
        if let Some(s) = input.service_id {
            let ok: bool = self.conn.query_row("SELECT EXISTS (SELECT 1 FROM services WHERE id = ? AND active = 1)", [s], |r| r.get(0))?;
            if !ok {
                return Err(Error::invalid("Ese servicio ya no está disponible."));
            }
        }
        let now = self.now_iso();
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO appointments (client_id, barber_id, service_id, starts_at, created_by, created_at) VALUES (?,?,?,?,?,?)",
            params![input.client_id, barber, input.service_id, starts, actor.id, now],
        )?;
        let id = tx.last_insert_rowid();
        audit(&tx, &now, Some(actor.id), "appointment_create", "appointment", Some(id))?;
        tx.commit()?;
        Ok(id)
    }

    pub fn set_appointment_status(&mut self, actor: &Actor, id: i64, status: AppointmentStatus) -> Result<()> {
        let (client, current): (Option<i64>, String) = self
            .conn
            .query_row("SELECT client_id, status FROM appointments WHERE id = ?", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?
            .ok_or(NO_APPOINTMENT)?;
        match client {
            Some(c) => {
                self.accessible(actor, c).map_err(|_| NO_APPOINTMENT)?;
            }
            None => actor.require_owner()?,
        }
        if current == "done" {
            return Err(Error::Conflict("Esa cita ya tiene la visita guardada.".into()));
        }
        // Reabrir una cita cancelada de otro día u hoy devuelve acceso a la ficha: solo el responsable.
        if current == "cancelled" {
            actor.require_owner()?;
        }
        let s = match status {
            AppointmentStatus::Booked => "booked",
            AppointmentStatus::Cancelled => "cancelled",
            AppointmentStatus::NoShow => "no_show",
        };
        self.conn.execute("UPDATE appointments SET status = ? WHERE id = ?", params![s, id])?;
        audit(&self.conn, &self.now_iso(), Some(actor.id), &format!("appointment_{s}"), "appointment", Some(id))
    }

    fn check_barber(&self, id: i64) -> Result<()> {
        let ok: bool = self.conn.query_row("SELECT EXISTS (SELECT 1 FROM users WHERE id = ? AND active = 1)", [id], |r| r.get(0))?;
        if ok { Ok(()) } else { Err(Error::invalid("Esa persona ya no está en el equipo.")) }
    }

    // ---- Visitas ----

    /// Guarda la visita, las preferencias y el estado de la cita en una sola transacción.
    pub fn create_visit(&mut self, actor: &Actor, client_id: i64, input: &VisitInput) -> Result<i64> {
        let client = self.accessible(actor, client_id)?;
        if !(8..=64).contains(&input.request_id.len()) {
            return Err(Error::invalid("Falta el identificador del guardado."));
        }
        let previous: Option<(i64, i64, i64)> = self
            .conn
            .query_row("SELECT id, client_id, created_by FROM visits WHERE request_id = ?", [&input.request_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?;
        if let Some((id, c, by)) = previous {
            return if c == client_id && by == actor.id { Ok(id) } else { Err(Error::Conflict("Ese guardado ya se usó.".into())) };
        }

        if !PAYMENT_METHODS.iter().any(|(k, _)| *k == input.payment_method) {
            return Err(Error::invalid("Elige cómo ha pagado."));
        }
        let cut_notes = clean_text(&input.cut_notes, 500, "Notas del corte")?;
        let next_topic = clean_text(&input.next_topic, 200, "Tema pendiente")?;
        if next_topic.is_some() && !client.consents.profile {
            return Err(Error::Consent("Para guardar temas personales hace falta el permiso de ficha."));
        }
        let barber = if actor.is_owner() { input.barber_id.unwrap_or(actor.id) } else { actor.id };
        self.check_barber(barber)?;

        let mut ids = input.service_ids.clone();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() || ids.len() > 10 {
            return Err(Error::invalid("Elige entre 1 y 10 servicios."));
        }

        let now = self.now();
        let mut visited_at = now;
        if let Some(a) = input.appointment_id {
            let row: Option<(Option<i64>, String, String)> = self
                .conn
                .query_row("SELECT client_id, status, starts_at FROM appointments WHERE id = ?", [a], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .optional()?;
            let (c, status, starts) = row.ok_or(NO_APPOINTMENT)?;
            if c != Some(client_id) {
                return Err(Error::invalid("Esa cita es de otro cliente."));
            }
            match status.as_str() {
                "done" => return Err(Error::Conflict("Esa cita ya tiene la visita guardada.".into())),
                "cancelled" => return Err(Error::Conflict("Esa cita está cancelada.".into())),
                _ => {}
            }
            // El responsable puede ponerse al día con citas de días anteriores: cuentan en su fecha real.
            let (today, tomorrow) = self.day_range(self.today())?;
            if starts >= tomorrow {
                return Err(Error::invalid("Esa cita es de otro día. Ciérrala cuando llegue."));
            }
            if actor.is_owner() && starts < today {
                visited_at = parse_iso(&starts)?;
            }
        }

        let now = iso(now);
        let tx = self.conn.transaction()?;
        let mut sum = 0;
        let mut prices = Vec::new();
        for id in ids {
            let price: Option<i64> =
                tx.query_row("SELECT price_cents FROM services WHERE id = ? AND active = 1", [id], |r| r.get(0)).optional()?;
            let price = price.ok_or_else(|| Error::invalid("Uno de los servicios ya no está disponible."))?;
            sum += price;
            prices.push((id, price));
        }
        let total = input.total_eur.map(cents).transpose()?.unwrap_or(sum);
        tx.execute(
            "INSERT INTO visits (request_id, client_id, barber_id, appointment_id, visited_at, payment_method, total_cents, cut_notes, next_topic, created_by, created_at)
             VALUES (?,?,?,?,?,?,?,?,?,?,?)",
            params![input.request_id, client_id, barber, input.appointment_id, iso(visited_at), input.payment_method, total, cut_notes, next_topic, actor.id, now],
        )?;
        let visit = tx.last_insert_rowid();
        for (id, price) in prices {
            tx.execute("INSERT INTO visit_services (visit_id, service_id, price_cents) VALUES (?,?,?)", params![visit, id, price])?;
        }
        if let Some(a) = input.appointment_id {
            tx.execute("UPDATE appointments SET status = 'done' WHERE id = ?", [a])?;
        }
        save_traits(&tx, &client, &input.traits)?;
        audit(&tx, &now, Some(actor.id), "visit_create", "visit", Some(visit))?;
        tx.commit()?;
        Ok(visit)
    }
}
