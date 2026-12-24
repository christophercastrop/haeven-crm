//! Datos y reglas de una barbería: permisos, consentimientos, visitas, fotos y copias. Sin red.

pub mod backup;
pub mod catalog;
pub mod clients;
mod db;
mod error;
pub mod mailbox;
pub mod photos;
pub mod users;
pub mod visits;

pub use db::{Clock, Store};
pub use error::{Error, Result};
pub use users::{Actor, Role};

/// Últimos accesos y cambios, para el responsable.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditRow {
    pub at: String,
    pub user: Option<String>,
    pub action: String,
    pub entity: String,
    pub entity_id: Option<i64>,
}

impl Store {
    pub fn audit_rows(&self, actor: &Actor) -> Result<Vec<AuditRow>> {
        actor.require_owner()?;
        let mut st = self.conn.prepare(
            "SELECT a.at, u.name, a.action, a.entity, a.entity_id FROM audit_log a LEFT JOIN users u ON u.id = a.user_id ORDER BY a.id DESC LIMIT 300",
        )?;
        let rows = st.query_map([], |r| {
            Ok(AuditRow {
                at: r.get(0)?,
                user: r.get(1)?,
                action: r.get(2)?,
                entity: r.get(3)?,
                entity_id: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
