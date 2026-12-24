use std::path::PathBuf;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use haeven_core::backup::{RestoreReport, backup_time, check_backup, generate_passphrase, list_backups};
use haeven_core::{Error, Result, Store};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{Auth, FromPc};
use crate::{ApiError, App, Body, blocking};

/// Dónde se guarda la frase de las copias. En el PC será el Administrador de credenciales de Windows.
pub trait Secrets: Send + Sync {
    fn passphrase(&self) -> Result<Option<String>>;
    fn set_passphrase(&self, value: &str) -> Result<()>;
}

/// Solo para desarrollo: archivo junto a los datos, sin protección añadida.
pub struct FileSecrets(pub PathBuf);

impl Secrets for FileSecrets {
    fn passphrase(&self) -> Result<Option<String>> {
        match std::fs::read_to_string(&self.0) {
            Ok(s) => Ok(Some(s.trim().to_owned())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn set_passphrase(&self, value: &str) -> Result<()> {
        Ok(std::fs::write(&self.0, value)?)
    }
}

const FOLDER: &str = "backup_dir";

fn folder(s: &Store) -> Result<(PathBuf, bool)> {
    Ok(match s.setting(FOLDER)? {
        Some(p) => (p.into(), true),
        None => (s.data_dir().join("copias"), false),
    })
}

fn no_passphrase() -> Error {
    Error::Conflict("Primero hay que crear la frase de las copias.".into())
}

async fn run(app: &App) -> std::result::Result<(), ApiError> {
    let _one = app.backup_lock.lock().await;
    let a = app.clone();
    let result = async {
        let phrase = blocking(move || a.config.secrets.passphrase()?.ok_or_else(no_passphrase)).await?;
        // La instantánea bloquea los datos un momento; cifrar y verificar ya no.
        let (snap, dir) = app.with(|s| Ok((s.snapshot()?, folder(s)?.0))).await?;
        blocking(move || snap.write(&dir, &phrase)).await
    }
    .await;
    *app.backup_error.lock().unwrap_or_else(|e| e.into_inner()) = result.as_ref().err().map(|e| e.message().to_owned());
    result.map(|_| ())
}

/// Copia diaria. Comprueba cada media hora, así que un PC que estaba apagado se pone al día al encender.
pub fn spawn_daily(app: App) {
    tokio::spawn(async move {
        loop {
            let a = app.clone();
            let due = app
                .with(move |s| {
                    let last = list_backups(&folder(s)?.0)?.last().and_then(|p| backup_time(p));
                    Ok(a.config.secrets.passphrase()?.is_some() && last.is_none_or(|t| s.now() - t > chrono::Duration::hours(24)))
                })
                .await;
            if due.unwrap_or(false) && let Err(e) = run(&app).await {
                tracing::error!("copia diaria: {}", e.message());
            }
            tokio::time::sleep(Duration::from_secs(30 * 60)).await;
        }
    });
}

pub(crate) async fn status(State(app): State<App>, Auth(actor): Auth) -> std::result::Result<Json<Value>, ApiError> {
    let a = app.clone();
    let mut v = app
        .with(move |s| {
            s.require_owner(&actor)?;
            let (dir, chosen) = folder(s)?;
            let all = list_backups(&dir)?;
            Ok(json!({
                "ready": a.config.secrets.passphrase()?.is_some(),
                "folder": dir.to_string_lossy(),
                // Sin carpeta elegida las copias están en el mismo disco: no protegen si se rompe.
                "sameDisk": !chosen,
                "count": all.len(),
                "last": all.last().and_then(|p| backup_time(p)),
            }))
        })
        .await?;
    v["error"] = json!(*app.backup_error.lock().unwrap_or_else(|e| e.into_inner()));
    Ok(Json(v))
}

pub(crate) async fn run_now(State(app): State<App>, Auth(actor): Auth) -> std::result::Result<Json<Value>, ApiError> {
    let a = actor.clone();
    app.with(move |s| s.require_owner(&a)).await?;
    run(&app).await?;
    status(State(app), Auth(actor)).await
}

/// Restaura la última copia en una carpeta temporal y cuenta lo que hay dentro.
pub(crate) async fn check(State(app): State<App>, Auth(actor): Auth) -> std::result::Result<Json<RestoreReport>, ApiError> {
    let (dir, scratch) = app
        .with(move |s| {
            s.require_owner(&actor)?;
            Ok((folder(s)?.0, s.data_dir().to_owned()))
        })
        .await?;
    let _one = app.backup_lock.lock().await;
    let a = app.clone();
    let report = blocking(move || {
        let phrase = a.config.secrets.passphrase()?.ok_or_else(no_passphrase)?;
        let last = list_backups(&dir)?.pop().ok_or(Error::NotFound("Todavía no hay ninguna copia."))?;
        check_backup(&last, &phrase, &scratch)
    })
    .await?;
    Ok(Json(report))
}

/// Devuelve la frase para apuntarla en papel; la crea si no existe. Solo en la pantalla del PC.
pub(crate) async fn passphrase(State(app): State<App>, _: FromPc, Auth(actor): Auth) -> std::result::Result<Json<Value>, ApiError> {
    let a = app.clone();
    let phrase = app
        .with(move |s| {
            s.require_owner(&actor)?;
            if let Some(p) = a.config.secrets.passphrase()? {
                return Ok(p);
            }
            let p = generate_passphrase();
            a.config.secrets.set_passphrase(&p)?;
            Ok(p)
        })
        .await?;
    Ok(Json(json!({ "passphrase": phrase })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Folder {
    path: String,
}

pub(crate) async fn set_folder(
    State(app): State<App>,
    _: FromPc,
    Auth(actor): Auth,
    Body(b): Body<Folder>,
) -> std::result::Result<Json<Value>, ApiError> {
    let a = actor.clone();
    app.with(move |s| {
        s.require_owner(&a)?;
        let dir = PathBuf::from(b.path.trim());
        if !dir.is_absolute() || !dir.is_dir() {
            return Err(Error::invalid("Esa carpeta no existe. Escribe la ruta completa, por ejemplo E:\\Copias."));
        }
        tempfile::tempfile_in(&dir).map_err(|_| Error::invalid("No se puede escribir en esa carpeta."))?;
        s.set_setting(FOLDER, &dir.to_string_lossy())
    })
    .await?;
    status(State(app), Auth(actor)).await
}
