//! Conexión con el buzón de Treatwell. La contraseña entra una vez y no vuelve a salir por ninguna ruta.

use std::time::Duration;

use axum::Json;
use axum::extract::State;
use haeven_core::mailbox::{MailPosition, SeenMail, clean_address, clean_app_password};
use haeven_core::{Error, Result};
use haeven_mail::{Batch, Cursor, Login};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{Auth, FromPc};
use crate::{ApiError, App, Body, blocking};

const EVERY: Duration = Duration::from_secs(2 * 60);
/// Insistir con una contraseña que Google rechaza puede bloquear la cuenta.
const AFTER_REJECTED: Duration = Duration::from_secs(30 * 60);

fn split(address: String, b: Batch) -> (MailPosition, Vec<SeenMail>) {
    let to = MailPosition {
        address,
        validity: b.cursor.validity,
        last_uid: b.cursor.last_uid,
    };
    let mails = b
        .mails
        .into_iter()
        .map(|m| SeenMail {
            message_id: m.message_id,
            uid: m.uid,
            received_at: m.received_at,
            trusted: m.origin.trusted,
            signer: m.origin.signer,
        })
        .collect();
    (to, mails)
}

/// Una lectura. Devuelve cuánto esperar hasta la siguiente.
async fn round(app: &App) -> std::result::Result<Duration, ApiError> {
    let _one = app.mail_lock.lock().await;
    let Some(at) = app.with(|s| s.mail_position()).await? else {
        return Ok(EVERY);
    };
    let a = app.clone();
    let Some(password) = blocking(move || a.config.secrets.mail_password()).await? else {
        let msg = "Falta la contraseña en este PC. Vuelve a conectar el correo en Ajustes.";
        app.with(move |s| s.record_mail_error(&at.address, msg))
            .await?;
        return Ok(EVERY);
    };
    let login = Login {
        address: at.address.clone(),
        password,
    };
    let from = Cursor {
        validity: at.validity,
        last_uid: at.last_uid,
    };
    match app.config.mail.fetch(&login, from).await {
        Ok(batch) => {
            let (to, mails) = split(at.address, batch);
            app.with(move |s| s.record_mail(&to, &mails)).await?;
            Ok(EVERY)
        }
        Err(e) => {
            tracing::warn!("correo: {e}");
            let wait = match e {
                haeven_mail::Error::Login => AFTER_REJECTED,
                _ => EVERY,
            };
            app.with(move |s| s.record_mail_error(&at.address, &e.to_string()))
                .await?;
            Ok(wait)
        }
    }
}

/// Lee el buzón cada dos minutos mientras haya uno conectado.
pub fn spawn_mail(app: App) {
    tokio::spawn(async move {
        loop {
            let wait = round(&app).await.unwrap_or_else(|e| {
                tracing::error!("correo: {}", e.message());
                EVERY
            });
            // Al volver a conectar no se espera la media hora de una contraseña rechazada.
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = app.mail_wake.notified() => {}
            }
        }
    });
}

pub(crate) async fn status(
    State(app): State<App>,
    Auth(actor): Auth,
) -> std::result::Result<Json<Value>, ApiError> {
    app.with(move |s| Ok(Json(json!({ "mailbox": s.mail_status(&actor)? }))))
        .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Connect {
    address: String,
    password: String,
}

/// Entra en el buzón antes de guardar nada: lo que queda guardado ha funcionado al menos una vez.
pub(crate) async fn connect(
    State(app): State<App>,
    _: FromPc,
    Auth(actor): Auth,
    Body(b): Body<Connect>,
) -> std::result::Result<Json<Value>, ApiError> {
    let who = actor.clone();
    app.with(move |s| s.require_owner(&who)).await?;
    let login = Login {
        address: clean_address(&b.address)?,
        password: clean_app_password(&b.password)?,
    };
    {
        let _one = app.mail_lock.lock().await;
        let batch = app
            .config
            .mail
            .fetch(&login, Cursor::default())
            .await
            .map_err(|e| Error::Invalid(e.to_string()))?;
        let (a, who) = (app.clone(), actor.clone());
        let (to, mails) = split(login.address, batch);
        app.with(move |s| {
            // Otra vez: el acceso ha podido retirarse mientras Gmail contestaba.
            s.require_owner(&who)?;
            a.config.secrets.set_mail_password(Some(&login.password))?;
            s.connect_mailbox(&who, &to.address)?;
            s.record_mail(&to, &mails)
        })
        .await?;
    }
    app.mail_wake.notify_one();
    status(State(app), Auth(actor)).await
}

pub(crate) async fn check(
    State(app): State<App>,
    _: FromPc,
    Auth(actor): Auth,
) -> std::result::Result<Json<Value>, ApiError> {
    let who = actor.clone();
    app.with(move |s| s.require_owner(&who)).await?;
    round(&app).await?;
    status(State(app), Auth(actor)).await
}

pub(crate) async fn disconnect(
    State(app): State<App>,
    _: FromPc,
    Auth(actor): Auth,
) -> std::result::Result<Json<Value>, ApiError> {
    let (a, who) = (app.clone(), actor.clone());
    app.with(move |s| -> Result<()> {
        // Primero deja de leer; si no se pudiera borrar la contraseña, el error lo dice.
        s.disconnect_mailbox(&who)?;
        a.config.secrets.set_mail_password(None)
    })
    .await?;
    status(State(app), Auth(actor)).await
}
