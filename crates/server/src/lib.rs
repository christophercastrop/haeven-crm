//! API HTTP para la ventana del PC y los móviles de la red local.

mod auth;
mod backups;
mod device;
mod guard;
mod mail;
mod routes;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::extract::{FromRequest, Request};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use haeven_core::{Error, Store};
use tokio::sync::Semaphore;

pub use backups::{FileSecrets, Secrets, spawn_daily as spawn_daily_backups};
pub use device::{Desktop, Notice, spawn_notices};
pub use haeven_mail as mailbox;
pub use mail::spawn_mail;
pub use routes::router;

pub struct Config {
    /// Interfaz compilada (web/dist).
    pub web_dir: Option<PathBuf>,
    pub secrets: Arc<dyn Secrets>,
    pub mail: Arc<dyn haeven_mail::Source>,
    /// Puerto en el que escucha, para enseñar la dirección al móvil.
    pub port: u16,
    /// Lo que solo sabe hacer la app de escritorio. `None` en el servidor sin ventana.
    pub desktop: Option<Arc<dyn Desktop>>,
}

pub struct Inner {
    store: Mutex<Store>,
    attempts: auth::Attempts,
    /// El hash del PIN y las fotos gastan mucha CPU y memoria: se limita cuántos van a la vez.
    pin_slots: Semaphore,
    photo_slots: Semaphore,
    backup_lock: tokio::sync::Mutex<()>,
    backup_error: Mutex<Option<String>>,
    /// Una lectura del buzón a la vez.
    mail_lock: tokio::sync::Mutex<()>,
    mail_wake: tokio::sync::Notify,
    /// Uso desde el móvil. Se consulta en cada petición, así que apagarlo corta al instante.
    lan: AtomicBool,
    config: Config,
}

#[derive(Clone)]
pub struct App(Arc<Inner>);

impl std::ops::Deref for App {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl App {
    pub fn new(store: Store, config: Config) -> Self {
        // Si no se puede leer el ajuste, cerrado.
        let lan = store.setting(device::LAN).ok().flatten().as_deref() == Some("1");
        App(Arc::new(Inner {
            lan: AtomicBool::new(lan),
            store: Mutex::new(store),
            attempts: Default::default(),
            pin_slots: Semaphore::new(2),
            photo_slots: Semaphore::new(2),
            backup_lock: Default::default(),
            backup_error: Default::default(),
            mail_lock: Default::default(),
            mail_wake: Default::default(),
            config,
        }))
    }

    /// Ejecuta una operación con los datos fuera del hilo de red.
    pub async fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Store) -> haeven_core::Result<T> + Send + 'static,
    ) -> Result<T, ApiError> {
        let app = self.clone();
        blocking(move || {
            // Un pánico anterior no deja datos a medias (cada escritura es una transacción): se puede seguir.
            let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut store)
        })
        .await
    }
}

pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> haeven_core::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ApiError::from(Error::internal(e)))?
        .map_err(ApiError::from)
}

/// Atiende hasta que falle. La dirección de quien llama es la del socket: de ella dependen los permisos.
pub async fn serve(listener: tokio::net::TcpListener, router: axum::Router) -> std::io::Result<()> {
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await
}

pub struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    pub(crate) fn new(status: StatusCode, message: impl Into<String>) -> Self {
        ApiError {
            status,
            message: message.into(),
        }
    }
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl From<Error> for ApiError {
    fn from(e: Error) -> Self {
        let status = match &e {
            Error::Unauthenticated => StatusCode::UNAUTHORIZED,
            Error::OwnerOnly | Error::Forbidden(_) => StatusCode::FORBIDDEN,
            Error::NotFound(_) => StatusCode::NOT_FOUND,
            Error::Invalid(_) | Error::Consent(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Error::Conflict(_) => StatusCode::CONFLICT,
            Error::Internal(detail) => {
                // El detalle va al registro, no a la pantalla: puede incluir rutas del PC.
                tracing::error!("{detail}");
                return ApiError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Algo ha fallado y no se ha guardado. Vuelve a intentarlo.",
                );
            }
        };
        ApiError::new(status, e.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(serde_json::json!({ "error": self.message })),
        )
            .into_response()
    }
}

/// Cuerpo JSON con errores en el mismo formato que el resto de la API.
pub(crate) struct Body<T>(pub T);

impl<T, S> FromRequest<S> for Body<T>
where
    T: serde::de::DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;
    async fn from_request(req: Request, state: &S) -> Result<Self, ApiError> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(v)) => Ok(Body(v)),
            Err(e) => {
                tracing::warn!("cuerpo no válido: {}", e.status());
                Err(ApiError::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "Los datos enviados no son válidos.",
                ))
            }
        }
    }
}
