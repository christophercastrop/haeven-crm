//! Estado del buzón de Treatwell. Lo que toca una persona pide responsable; lo que usa el lector en segundo
//! plano no da acceso a ninguna ficha.

use chrono::{DateTime, Duration, Utc};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::db::{audit, iso, parse_iso};
use crate::{Actor, Error, Result, Store};

/// Más que los 30 días que se releen si Gmail renumera el buzón, para seguir reconociendo lo ya visto.
const KEEP_DAYS: i64 = 40;
const FAIL_MINUTES: i64 = 30;
const SILENT_DAYS: i64 = 3;

/// Un correo tal como lo entrega el lector.
#[derive(Debug, Clone)]
pub struct SeenMail {
    pub message_id: String,
    pub uid: u32,
    pub received_at: DateTime<Utc>,
    pub trusted: bool,
    pub signer: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailPosition {
    pub address: String,
    pub validity: u32,
    pub last_uid: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailStatus {
    pub address: String,
    pub last_ok: Option<String>,
    pub error: Option<String>,
    /// Último correo con firma de Treatwell.
    pub last_mail: Option<String>,
    pub received: i64,
    pub rejected: i64,
    /// Quién firma lo rechazado: si Treatwell usa otro dominio, se ve aquí.
    pub rejected_signers: Vec<String>,
}

impl Store {
    pub fn mail_status(&self, actor: &Actor) -> Result<Option<MailStatus>> {
        actor.require_owner()?;
        let Some((address, last_ok, error)) = self
            .conn
            .query_row("SELECT address, last_ok_at, error FROM mailbox", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?
        else {
            return Ok(None);
        };
        let (last_mail, received, rejected) = self.conn.query_row(
            "SELECT max(CASE WHEN trusted THEN received_at END), count(*) FILTER (WHERE trusted), count(*) FILTER (WHERE NOT trusted) FROM mail_messages",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let mut st = self.conn.prepare(
            "SELECT DISTINCT signer FROM mail_messages WHERE NOT trusted ORDER BY signer LIMIT 5",
        )?;
        let rejected_signers = st
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some(MailStatus {
            address,
            last_ok,
            error,
            last_mail,
            received,
            rejected,
            rejected_signers,
        }))
    }

    /// Guarda el buzón, ya comprobado. Empieza a leer desde el principio.
    pub fn connect_mailbox(&mut self, actor: &Actor, address: &str) -> Result<()> {
        actor.require_owner()?;
        let now = self.now_iso();
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO mailbox (id, address, connected_at) VALUES (1, ?, ?)",
            [address, &now],
        )?;
        audit(&tx, &now, Some(actor.id), "mail_connect", "mailbox", None)?;
        Ok(tx.commit()?)
    }

    pub fn disconnect_mailbox(&mut self, actor: &Actor) -> Result<()> {
        actor.require_owner()?;
        let now = self.now_iso();
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM mailbox", [])?;
        audit(
            &tx,
            &now,
            Some(actor.id),
            "mail_disconnect",
            "mailbox",
            None,
        )?;
        Ok(tx.commit()?)
    }

    pub fn mail_position(&self) -> Result<Option<MailPosition>> {
        Ok(self
            .conn
            .query_row(
                "SELECT address, uid_validity, last_uid FROM mailbox",
                [],
                |r| {
                    Ok(MailPosition {
                        address: r.get(0)?,
                        validity: r.get(1)?,
                        last_uid: r.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    /// Anota lo leído y avanza, todo o nada. Si mientras tanto se ha desconectado o cambiado el buzón, no hace nada.
    pub fn record_mail(&mut self, to: &MailPosition, mails: &[SeenMail]) -> Result<()> {
        let now = self.now();
        let tx = self.conn.transaction()?;
        let same = tx.execute(
            "UPDATE mailbox SET uid_validity = ?, last_uid = ?, last_ok_at = ?, failing_since = NULL, error = NULL WHERE address = ?",
            params![to.validity, to.last_uid, iso(now), to.address],
        )?;
        if same == 0 {
            return Ok(());
        }
        for m in mails {
            let id = if m.message_id.is_empty() {
                format!("{}/{}/{}", to.address, to.validity, m.uid)
            } else {
                m.message_id.clone()
            };
            tx.execute(
                "INSERT OR IGNORE INTO mail_messages (key, received_at, trusted, signer) VALUES (?,?,?,?)",
                params![hex::encode(Sha256::digest(id.as_bytes())), iso(m.received_at), m.trusted, m.signer],
            )?;
        }
        tx.execute(
            "DELETE FROM mail_messages WHERE received_at < ?",
            [iso(now - Duration::days(KEEP_DAYS))],
        )?;
        Ok(tx.commit()?)
    }

    pub fn record_mail_error(&self, address: &str, error: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE mailbox SET error = ?1, failing_since = coalesce(failing_since, ?2) WHERE address = ?3",
            [error, &self.now_iso(), address],
        )?;
        Ok(())
    }

    /// Lo que el responsable tiene que saber en la agenda: que las citas de Treatwell pueden estar faltando.
    pub fn mail_warning(&self, actor: &Actor) -> Result<Option<String>> {
        if !actor.is_owner() {
            return Ok(None);
        }
        type Row = (String, Option<String>, Option<String>, Option<String>);
        let row: Option<Row> = self
            .conn
            .query_row(
                "SELECT coalesce((SELECT max(received_at) FROM mail_messages WHERE trusted AND received_at > connected_at), connected_at), last_ok_at, failing_since, error FROM mailbox",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((last_mail, last_ok, failing, error)) = row else {
            return Ok(None);
        };
        let age = |t: &str| -> Result<Duration> { Ok(self.now() - parse_iso(t)?) };
        if let Some(since) = failing {
            return Ok((age(&since)? >= Duration::minutes(FAIL_MINUTES)).then(|| {
                format!(
                    "No se están leyendo los correos de Treatwell. {}",
                    error.unwrap_or_default()
                )
            }));
        }
        // Un PC recién encendido todavía no ha mirado: que no haya correos nuevos no significa nada.
        let fresh = match last_ok {
            Some(t) => age(&t)? < Duration::minutes(FAIL_MINUTES),
            None => false,
        };
        Ok(
            (fresh && age(&last_mail)? >= Duration::days(SILENT_DAYS)).then(|| {
                format!(
                    "Hace {SILENT_DAYS} días o más que no llega ningún correo de Treatwell. Comprueba el reenvío."
                )
            }),
        )
    }
}

/// Dirección que se puede enviar al servidor sin sorpresas.
pub fn clean_address(raw: &str) -> Result<String> {
    let a = raw.trim().to_ascii_lowercase();
    let ok = a.len() <= 254
        && a.split_once('@').is_some_and(|(user, domain)| {
            !user.is_empty()
                && domain.contains('.')
                && user
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
                && domain
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".-".contains(c))
        });
    if ok {
        Ok(a)
    } else {
        Err(Error::invalid(
            "Escribe la dirección completa, por ejemplo citas@gmail.com.",
        ))
    }
}

/// Google la enseña en cuatro grupos de cuatro letras. Así se detecta a quien escribe su contraseña normal
/// antes de enviarla a ningún sitio.
pub fn clean_app_password(raw: &str) -> Result<String> {
    let p: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if p.len() == 16 && p.chars().all(|c| c.is_ascii_alphabetic()) {
        Ok(p.to_ascii_lowercase())
    } else {
        Err(Error::invalid(
            "La contraseña de aplicación son 16 letras que da Google. No es la contraseña de la cuenta.",
        ))
    }
}
