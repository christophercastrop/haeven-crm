use argon2::{Argon2, PasswordHasher, PasswordVerifier, password_hash::phc::PasswordHash};
use chrono::Duration;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::db::{audit, iso};
use crate::{Error, Result, Store};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Barber,
}

impl Role {
    fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Barber => "barber",
        }
    }
    /// Un valor desconocido recibe el papel con menos permisos.
    fn parse(s: &str) -> Role {
        if s == "owner" {
            Role::Owner
        } else {
            Role::Barber
        }
    }
}

/// Persona con sesión abierta. Solo se obtiene de `Store::resolve_session`/`open_session`.
#[derive(Debug, Clone, Serialize)]
pub struct Actor {
    pub id: i64,
    pub name: String,
    pub role: Role,
}

impl Actor {
    pub fn is_owner(&self) -> bool {
        self.role == Role::Owner
    }
    pub(crate) fn require_owner(&self) -> Result<()> {
        if self.is_owner() {
            Ok(())
        } else {
            Err(Error::OwnerOnly)
        }
    }
}

#[derive(Debug, Serialize)]
pub struct UserName {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct UserRow {
    pub id: i64,
    pub name: String,
    pub role: Role,
    pub active: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UserPatch {
    pub active: Option<bool>,
    pub pin: Option<String>,
}

/// Sesiones de una jornada: un móvil olvidado no queda abierto días.
pub const SESSION_HOURS: i64 = 12;

pub fn valid_pin(pin: &str) -> bool {
    pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit())
}

/// Lento a propósito (Argon2id). Llamar sin tener bloqueado el `Store`.
pub fn hash_pin(pin: &str) -> Result<String> {
    if !valid_pin(pin) {
        return Err(Error::invalid("El PIN debe tener 6 números."));
    }
    if pin.bytes().all(|b| b == pin.as_bytes()[0])
        || "0123456789".contains(pin)
        || "9876543210".contains(pin)
    {
        return Err(Error::invalid(
            "Ese PIN es demasiado fácil. Evita números repetidos o seguidos.",
        ));
    }
    Ok(Argon2::default()
        .hash_password(pin.as_bytes())
        .map_err(Error::internal)?
        .to_string())
}

/// Lento a propósito. Con `None` (usuario inexistente o de baja) hace el mismo trabajo y devuelve `false`,
/// para no revelar por el tiempo de respuesta quién existe.
pub fn verify_pin(pin: &str, hash: Option<&str>) -> bool {
    static DUMMY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let dummy = DUMMY.get_or_init(|| {
        Argon2::default()
            .hash_password(b"nunca-coincide")
            .expect("hash")
            .to_string()
    });
    let ok = PasswordHash::new(hash.unwrap_or(dummy)).is_ok_and(|h| {
        Argon2::default()
            .verify_password(pin.as_bytes(), &h)
            .is_ok()
    });
    ok && hash.is_some()
}

fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn clean_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 40 {
        return Err(Error::invalid("Escribe un nombre de hasta 40 letras."));
    }
    Ok(name.to_owned())
}

fn insert_user(
    conn: &Connection,
    now: &str,
    name: &str,
    role: Role,
    pin_hash: &str,
) -> Result<i64> {
    let n = conn.execute(
        "INSERT INTO users (name, role, pin_hash, created_at) VALUES (?,?,?,?) ON CONFLICT (name) DO NOTHING",
        params![clean_name(name)?, role.as_str(), pin_hash, now],
    )?;
    if n == 0 {
        return Err(Error::Conflict("Ya hay alguien con ese nombre.".into()));
    }
    Ok(conn.last_insert_rowid())
}

impl Store {
    pub fn needs_setup(&self) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT NOT EXISTS (SELECT 1 FROM users)", [], |r| r.get(0))?)
    }

    /// Primera configuración. Solo funciona mientras no exista ningún usuario.
    pub fn create_first_owner(&mut self, name: &str, pin_hash: &str) -> Result<i64> {
        let now = self.now_iso();
        let tx = self.conn.transaction()?;
        let empty: bool =
            tx.query_row("SELECT NOT EXISTS (SELECT 1 FROM users)", [], |r| r.get(0))?;
        if !empty {
            return Err(Error::Conflict("La app ya está configurada.".into()));
        }
        let id = insert_user(&tx, &now, name, Role::Owner, pin_hash)?;
        audit(&tx, &now, Some(id), "setup", "user", Some(id))?;
        tx.commit()?;
        Ok(id)
    }

    /// Pantalla de entrada: solo nombres, sin papel ni usuarios de baja.
    pub fn login_names(&self) -> Result<Vec<UserName>> {
        let mut st = self.conn.prepare(
            "SELECT id, name FROM users WHERE active = 1 ORDER BY role = 'barber', name",
        )?;
        let rows = st.query_map([], |r| {
            Ok(UserName {
                id: r.get(0)?,
                name: r.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn pin_hash_of(&self, user_id: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT pin_hash FROM users WHERE id = ? AND active = 1",
                [user_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Abre sesión tras verificar el PIN. `verified_hash` debe ser el hash comprobado: si entre medias
    /// cambió el PIN o se dio de baja al usuario, no se abre.
    pub fn open_session(&self, user_id: i64, verified_hash: &str) -> Result<(String, Actor)> {
        let actor = self
            .conn
            .query_row(
                "SELECT id, name, role FROM users WHERE id = ? AND active = 1 AND pin_hash = ?",
                params![user_id, verified_hash],
                actor_row,
            )
            .optional()?
            .ok_or(Error::Unauthenticated)?;
        let token = hex::encode(rand::random::<[u8; 32]>());
        let now = self.now();
        self.conn
            .execute("DELETE FROM sessions WHERE expires_at <= ?", [iso(now)])?;
        self.conn.execute(
            "INSERT INTO sessions (token_hash, user_id, expires_at) VALUES (?,?,?)",
            params![
                token_hash(&token),
                user_id,
                iso(now + Duration::hours(SESSION_HOURS))
            ],
        )?;
        audit(
            &self.conn,
            &iso(now),
            Some(user_id),
            "login",
            "user",
            Some(user_id),
        )?;
        Ok((token, actor))
    }

    pub fn record_failed_login(&self, user_id: i64) -> Result<()> {
        audit(
            &self.conn,
            &self.now_iso(),
            None,
            "login_failed",
            "user",
            Some(user_id),
        )
    }

    pub fn resolve_session(&self, token: &str) -> Result<Actor> {
        self.conn
            .query_row(
                "SELECT u.id, u.name, u.role FROM sessions s JOIN users u ON u.id = s.user_id
                 WHERE s.token_hash = ? AND s.expires_at > ? AND u.active = 1",
                params![token_hash(token), self.now_iso()],
                actor_row,
            )
            .optional()?
            .ok_or(Error::Unauthenticated)
    }

    pub fn close_session(&self, token: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM sessions WHERE token_hash = ?",
            [token_hash(token)],
        )?;
        Ok(())
    }

    /// Equipo activo, para elegir quién atendió.
    pub fn team(&self) -> Result<Vec<UserName>> {
        self.login_names()
    }

    pub fn users(&self, actor: &Actor) -> Result<Vec<UserRow>> {
        actor.require_owner()?;
        let mut st = self.conn.prepare(
            "SELECT id, name, role, active FROM users ORDER BY active DESC, role = 'barber', name",
        )?;
        let rows = st.query_map([], |r| {
            Ok(UserRow {
                id: r.get(0)?,
                name: r.get(1)?,
                role: Role::parse(&r.get::<_, String>(2)?),
                active: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn create_barber(&mut self, actor: &Actor, name: &str, pin_hash: &str) -> Result<i64> {
        actor.require_owner()?;
        let now = self.now_iso();
        let tx = self.conn.transaction()?;
        let id = insert_user(&tx, &now, name, Role::Barber, pin_hash)?;
        audit(&tx, &now, Some(actor.id), "user_create", "user", Some(id))?;
        tx.commit()?;
        Ok(id)
    }

    pub fn update_user(
        &mut self,
        actor: &Actor,
        id: i64,
        active: Option<bool>,
        pin_hash: Option<&str>,
    ) -> Result<()> {
        actor.require_owner()?;
        let now = self.now_iso();
        let tx = self.conn.transaction()?;
        let role: Option<String> = tx
            .query_row("SELECT role FROM users WHERE id = ?", [id], |r| r.get(0))
            .optional()?;
        let role = role.ok_or(Error::NotFound("No se encuentra a esa persona."))?;
        if let Some(on) = active {
            tx.execute("UPDATE users SET active = ? WHERE id = ?", params![on, id])?;
            let owners: i64 = tx.query_row(
                "SELECT count(*) FROM users WHERE role = 'owner' AND active = 1",
                [],
                |r| r.get(0),
            )?;
            if role == "owner" && owners == 0 {
                return Err(Error::Conflict(
                    "No se puede dar de baja al único responsable.".into(),
                ));
            }
        }
        if let Some(h) = pin_hash {
            tx.execute("UPDATE users SET pin_hash = ? WHERE id = ?", params![h, id])?;
        }
        if pin_hash.is_some() || active == Some(false) {
            tx.execute("DELETE FROM sessions WHERE user_id = ?", [id])?;
        }
        let action = if active == Some(false) {
            "user_deactivate"
        } else {
            "user_update"
        };
        audit(&tx, &now, Some(actor.id), action, "user", Some(id))?;
        tx.commit()?;
        Ok(())
    }
}

fn actor_row(r: &rusqlite::Row) -> rusqlite::Result<Actor> {
    Ok(Actor {
        id: r.get(0)?,
        name: r.get(1)?,
        role: Role::parse(&r.get::<_, String>(2)?),
    })
}
