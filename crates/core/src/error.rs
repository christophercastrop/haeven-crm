/// Errores de dominio. El servidor los traduce a códigos HTTP; el texto va dirigido a quien usa la app.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Tu sesión ha terminado. Vuelve a entrar con tu PIN.")]
    Unauthenticated,
    #[error("Solo el responsable puede hacer esto.")]
    OwnerOnly,
    #[error("{0}")]
    Forbidden(String),
    /// También se usa cuando existe pero no hay acceso: no se revela la existencia de fichas ajenas.
    #[error("{0}")]
    NotFound(&'static str),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Conflict(String),
    /// Falta un consentimiento del cliente.
    #[error("{0}")]
    Consent(&'static str),
    #[error("Error interno: {0}")]
    Internal(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn invalid(msg: impl Into<String>) -> Self {
        Error::Invalid(msg.into())
    }
    pub fn internal(e: impl std::fmt::Display) -> Self {
        Error::Internal(e.to_string())
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::internal(e)
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::internal(e)
    }
}
