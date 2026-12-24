use std::path::PathBuf;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::extract::multipart::Multipart;
use axum::http::StatusCode;
use haeven_core::backup::{
    RestoreReport, backup_time, check_backup, generate_passphrase, list_backups,
};
use haeven_core::{Error, Result, Store};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;

use crate::auth::{Auth, FromPc};
use crate::{ApiError, App, Body, blocking};

/// Dónde se guardan la frase de las copias y la contraseña del correo. En el PC es el Administrador de credenciales de Windows.
pub trait Secrets: Send + Sync {
    fn passphrase(&self) -> Result<Option<String>>;
    fn set_passphrase(&self, value: &str) -> Result<()>;
    fn mail_password(&self) -> Result<Option<String>>;
    /// `None` la borra.
    fn set_mail_password(&self, value: Option<&str>) -> Result<()>;
}

/// Solo para desarrollo: archivos en esta carpeta, sin protección añadida.
pub struct FileSecrets(pub PathBuf);

fn read_secret(p: PathBuf) -> Result<Option<String>> {
    match std::fs::read_to_string(p) {
        Ok(s) => Ok(Some(s.trim().to_owned())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

impl Secrets for FileSecrets {
    fn passphrase(&self) -> Result<Option<String>> {
        read_secret(self.0.join("frase-copias.txt"))
    }
    fn set_passphrase(&self, value: &str) -> Result<()> {
        Ok(std::fs::write(self.0.join("frase-copias.txt"), value)?)
    }
    fn mail_password(&self) -> Result<Option<String>> {
        read_secret(self.0.join("correo.txt"))
    }
    fn set_mail_password(&self, value: Option<&str>) -> Result<()> {
        let p = self.0.join("correo.txt");
        match value {
            Some(v) => Ok(std::fs::write(p, v)?),
            None if p.exists() => Ok(std::fs::remove_file(p)?),
            None => Ok(()),
        }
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
        let phrase =
            blocking(move || a.config.secrets.passphrase()?.ok_or_else(no_passphrase)).await?;
        // La instantánea bloquea los datos un momento; cifrar y verificar ya no.
        let (snap, dir) = app.with(|s| Ok((s.snapshot()?, folder(s)?.0))).await?;
        blocking(move || snap.write(&dir, &phrase)).await
    }
    .await;
    *app.backup_error.lock().unwrap_or_else(|e| e.into_inner()) =
        result.as_ref().err().map(|e| e.message().to_owned());
    result.map(|_| ())
}

/// Una app sin configurar no se copia, aunque Windows guarde la frase de una instalación anterior: la copia
/// vacía sería la más reciente, justo la que se elige para recuperar.
fn due(s: &Store, secrets: &dyn Secrets) -> Result<bool> {
    if s.needs_setup()? || secrets.passphrase()?.is_none() {
        return Ok(false);
    }
    let last = list_backups(&folder(s)?.0)?
        .last()
        .and_then(|p| backup_time(p));
    Ok(last.is_none_or(|t| s.now() - t > chrono::Duration::hours(24)))
}

/// Copia diaria. Comprueba cada media hora, así que un PC que estaba apagado se pone al día al encender.
pub fn spawn_daily(app: App) {
    tokio::spawn(async move {
        loop {
            let a = app.clone();
            let due = app.with(move |s| due(s, a.config.secrets.as_ref())).await;
            if due.unwrap_or(false)
                && let Err(e) = run(&app).await
            {
                tracing::error!("copia diaria: {}", e.message());
            }
            tokio::time::sleep(Duration::from_secs(30 * 60)).await;
        }
    });
}

pub(crate) async fn status(
    State(app): State<App>,
    Auth(actor): Auth,
) -> std::result::Result<Json<Value>, ApiError> {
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

pub(crate) async fn run_now(
    State(app): State<App>,
    Auth(actor): Auth,
) -> std::result::Result<Json<Value>, ApiError> {
    let a = actor.clone();
    app.with(move |s| s.require_owner(&a)).await?;
    run(&app).await?;
    status(State(app), Auth(actor)).await
}

/// Restaura la última copia en una carpeta temporal y cuenta lo que hay dentro.
pub(crate) async fn check(
    State(app): State<App>,
    Auth(actor): Auth,
) -> std::result::Result<Json<RestoreReport>, ApiError> {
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
        let last = list_backups(&dir)?
            .pop()
            .ok_or(Error::NotFound("Todavía no hay ninguna copia."))?;
        check_backup(&last, &phrase, &scratch)
    })
    .await?;
    Ok(Json(report))
}

/// Devuelve la frase para apuntarla en papel; la crea si no existe. Solo en la pantalla del PC.
pub(crate) async fn passphrase(
    State(app): State<App>,
    _: FromPc,
    Auth(actor): Auth,
) -> std::result::Result<Json<Value>, ApiError> {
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

/// Primera configuración en un PC nuevo a partir de una copia. Sin sesión, porque todavía no hay usuarios:
/// por eso exige estar en el PC y que la app esté vacía.
pub(crate) async fn recover(
    State(app): State<App>,
    _: FromPc,
    mut form: Multipart,
) -> std::result::Result<Json<RestoreReport>, ApiError> {
    let bad = |_| {
        ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "No se ha podido leer el archivo. Vuelve a elegirlo.",
        )
    };
    let dir = app
        .with(|s| {
            if s.needs_setup()? {
                Ok(s.data_dir().to_owned())
            } else {
                Err(Error::Conflict("La app ya está configurada.".into()))
            }
        })
        .await?;
    let mut phrase = String::new();
    let mut file = None;
    while let Some(mut part) = form.next_field().await.map_err(bad)? {
        match part.name() {
            Some("phrase") => phrase = part.text().await.map_err(bad)?,
            Some("file") => {
                // Una copia con fotos puede ocupar gigas: va directa al disco. Sigue cifrada y se borra sola.
                let tmp = tempfile::Builder::new()
                    .prefix("subida-")
                    .tempfile_in(&dir)
                    .map_err(Error::from)?;
                let mut out = tokio::fs::File::from_std(tmp.reopen().map_err(Error::from)?);
                while let Some(c) = part.chunk().await.map_err(bad)? {
                    out.write_all(&c).await.map_err(Error::from)?;
                }
                out.flush().await.map_err(Error::from)?;
                file = Some(tmp);
            }
            _ => {}
        }
    }
    let file = file.ok_or_else(|| {
        ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Elige el archivo de la copia.",
        )
    })?;
    let a = app.clone();
    let report = app
        .with(move |s| {
            let clean = phrase.trim().to_lowercase();
            let r = s.recover(file.path(), &clean, || {
                a.config.secrets.set_passphrase(&clean)
            })?;
            // La red de este PC puede ser otra: el responsable decide de nuevo si abre la app al móvil.
            a.lan.store(false, std::sync::atomic::Ordering::Relaxed);
            Ok(r)
        })
        .await?;
    Ok(Json(report))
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
            return Err(Error::invalid(
                "Esa carpeta no existe. Escribe la ruta completa, por ejemplo E:\\Copias.",
            ));
        }
        tempfile::tempfile_in(&dir)
            .map_err(|_| Error::invalid("No se puede escribir en esa carpeta."))?;
        s.set_setting(FOLDER, &dir.to_string_lossy())
    })
    .await?;
    status(State(app), Auth(actor)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_copia_diaria_espera_a_que_haya_datos_y_frase() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path()).unwrap();
        let secrets = FileSecrets(dir.path().to_owned());
        secrets.set_passphrase("frase").unwrap();
        assert!(!due(&s, &secrets).unwrap(), "sin configurar");
        s.create_first_owner("Dueño", "h").unwrap();
        assert!(due(&s, &secrets).unwrap());
        let copies = dir.path().join("copias");
        s.snapshot().unwrap().write(&copies, "frase").unwrap();
        assert!(!due(&s, &secrets).unwrap(), "ya hay una de hoy");
        let empty = FileSecrets(dir.path().join("nada"));
        std::fs::remove_dir_all(copies).unwrap();
        assert!(!due(&s, &empty).unwrap(), "sin frase");
    }
}
