use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Duration, LocalResult, NaiveDate, SecondsFormat, TimeZone, Utc};
use chrono_tz::Tz;
use rusqlite::{Connection, OptionalExtension, params};

use crate::{Error, Result};

/// Migraciones ordenadas; `PRAGMA user_version` guarda cuántas se han aplicado.
const MIGRATIONS: &[&str] = &[
    include_str!("schema.sql"),
    include_str!("migration2.sql"),
    include_str!("migration3.sql"),
];

pub type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

/// Acceso a los datos de UNA barbería. Toda la autorización vive en sus métodos, no en las rutas HTTP:
/// cualquier vía nueva (escritorio, lector de correo) pasa por los mismos controles.
pub struct Store {
    pub(crate) conn: Connection,
    pub(crate) data_dir: PathBuf,
    pub(crate) tz: Tz,
    pub(crate) clock: Clock,
}

pub(crate) fn iso(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub(crate) fn parse_iso(s: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .map_err(|_| Error::invalid("La fecha no es válida."))
}

impl Store {
    pub fn open(data_dir: &Path) -> Result<Self> {
        Self::open_with_clock(data_dir, Arc::new(Utc::now))
    }

    pub fn open_with_clock(data_dir: &Path, clock: Clock) -> Result<Self> {
        std::fs::create_dir_all(data_dir.join("photos"))?;
        let mut conn = Connection::open(data_dir.join("haeven.db"))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        // Lo borrado se sobrescribe: el derecho de supresión no debe dejar restos en el archivo.
        conn.pragma_update(None, "secure_delete", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        migrate(&mut conn, data_dir)?;
        let store = Store {
            conn,
            data_dir: data_dir.to_owned(),
            tz: chrono_tz::Europe::Madrid,
            clock,
        };
        store.sweep_orphan_photos()?;
        Ok(store)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn now(&self) -> DateTime<Utc> {
        (self.clock)()
    }

    pub(crate) fn now_iso(&self) -> String {
        iso(self.now())
    }

    pub fn today(&self) -> NaiveDate {
        self.now().with_timezone(&self.tz).date_naive()
    }

    /// Inicio y fin (excluido) de un día local, en UTC. Los días de cambio de hora duran 23 o 25 horas.
    pub(crate) fn day_range(&self, day: NaiveDate) -> Result<(String, String)> {
        let start = |d: NaiveDate| -> Result<DateTime<Utc>> {
            let midnight = d
                .and_hms_opt(0, 0, 0)
                .ok_or_else(|| Error::invalid("La fecha no es válida."))?;
            match self.tz.from_local_datetime(&midnight) {
                LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => Ok(t.with_timezone(&Utc)),
                LocalResult::None => Ok((self.tz.from_utc_datetime(&midnight)
                    + Duration::hours(1))
                .with_timezone(&Utc)),
            }
        };
        let next = day
            .succ_opt()
            .ok_or_else(|| Error::invalid("La fecha no es válida."))?;
        Ok((iso(start(day)?), iso(start(next)?)))
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }
}

pub(crate) fn audit(
    conn: &Connection,
    now: &str,
    user: Option<i64>,
    action: &str,
    entity: &str,
    id: Option<i64>,
) -> Result<()> {
    conn.execute(
        "INSERT INTO audit_log (user_id, action, entity, entity_id, at) VALUES (?,?,?,?,?)",
        params![user, action, entity, id, now],
    )?;
    Ok(())
}

fn migrate(conn: &mut Connection, data_dir: &Path) -> Result<()> {
    let current: usize =
        conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? as usize;
    if current > MIGRATIONS.len() {
        return Err(Error::Internal(format!(
            "los datos son de una versión más nueva (v{current}) que esta app (v{}). Actualiza la app.",
            MIGRATIONS.len()
        )));
    }
    if current > 0 && current < MIGRATIONS.len() {
        // Vuelta atrás ante una actualización fallida. VACUUM INTO da una copia consistente.
        let copy = data_dir.join(format!("antes-de-actualizar-v{current}.db"));
        if !copy.exists() {
            conn.execute("VACUUM INTO ?", [copy.to_string_lossy()])?;
        }
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}
