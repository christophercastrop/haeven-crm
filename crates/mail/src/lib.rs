//! Lector del buzón de Gmail. Solo lee: abre con `EXAMINE` y pide cabeceras con `BODY.PEEK`, así que no
//! marca, mueve ni borra nada.

mod origin;

use std::fmt::Debug;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use async_imap::Session;
use async_imap::error::Error as ImapError;
use async_imap::imap_proto::{MailboxDatum, Response, Status};
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use rustls::ClientConfig;
use rustls::pki_types::ServerName;
use rustls_platform_verifier::BuilderVerifierExt;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

pub use origin::{Origin, origin};

const HOST: &str = "imap.gmail.com";
const PORT: u16 = 993;
/// Una vuelta entera, para que un servidor que no contesta no deje el lector colgado.
const ROUND: Duration = Duration::from_secs(60);
/// Correos por vuelta; el resto queda para la siguiente.
const MAX_PER_ROUND: usize = 200;
const MAX_HEADER: usize = 64 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Gmail no acepta esa dirección y contraseña de aplicación.")]
    Login,
    #[error("No se puede conectar con Gmail. Comprueba que el PC tiene internet.")]
    Network,
    #[error("Gmail ha respondido algo inesperado.")]
    Protocol,
}

impl From<ImapError> for Error {
    fn from(e: ImapError) -> Self {
        // Sin el texto del servidor: puede traer la dirección o trozos de correos.
        match e {
            ImapError::Io(_) | ImapError::ConnectionLost => Error::Network,
            _ => Error::Protocol,
        }
    }
}

/// Hasta dónde se ha leído. Los UID solo valen mientras no cambie `validity`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cursor {
    pub validity: u32,
    pub last_uid: u32,
}

#[derive(Clone)]
pub struct Login {
    pub address: String,
    pub password: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mail {
    pub uid: u32,
    /// `Message-ID` de quien lo envió. Vacío si no trae.
    pub message_id: String,
    pub received_at: DateTime<Utc>,
    pub origin: Origin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    pub cursor: Cursor,
    pub mails: Vec<Mail>,
}

pub type Fetching<'a> = Pin<Box<dyn Future<Output = Result<Batch, Error>> + Send + 'a>>;

/// De dónde salen los correos. Existe para poder probar el resto sin una cuenta real.
pub trait Source: Send + Sync {
    fn fetch<'a>(&'a self, login: &'a Login, from: Cursor) -> Fetching<'a>;
}

/// El servidor va fijo: no se puede apuntar a otro ni quitar la comprobación del certificado.
pub struct Gmail;

impl Source for Gmail {
    fn fetch<'a>(&'a self, login: &'a Login, from: Cursor) -> Fetching<'a> {
        Box::pin(async move {
            let work = async { read(connect(HOST, PORT, tls()?).await?, login, from).await };
            tokio::time::timeout(ROUND, work)
                .await
                .unwrap_or(Err(Error::Network))
        })
    }
}

/// Certificados del sistema: algunos antivirus de Windows revisan el correo con el suyo. El cifrado se elige
/// aquí y no por defecto, porque otra librería de la app podría cambiarlo.
pub fn tls() -> Result<ClientConfig, Error> {
    let crypto = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(crypto)
        .with_safe_default_protocol_versions()
        .and_then(|b| b.with_platform_verifier())
        .map_err(|_| Error::Network)?;
    Ok(config.with_no_client_auth())
}

/// Conexión cifrada desde el primer byte. Si el certificado no vale, falla antes de enviar nada.
pub async fn connect(
    host: &'static str,
    port: u16,
    tls: ClientConfig,
) -> Result<TlsStream<TcpStream>, Error> {
    let name = ServerName::try_from(host).map_err(|_| Error::Network)?;
    let tcp = TcpStream::connect((host, port))
        .await
        .map_err(|_| Error::Network)?;
    TlsConnector::from(Arc::new(tls))
        .connect(name, tcp)
        .await
        .map_err(|_| Error::Network)
}

/// La búsqueda de la librería devuelve «ningún correo» si la conexión se corta o el servidor la rechaza, y
/// entonces se avanzaría sin haber leído. Esta solo vale si termina en OK.
async fn search<S>(session: &mut Session<S>, command: &str) -> Result<Vec<u32>, Error>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + Debug,
{
    let id = session.run_command(command).await?;
    let mut found = Vec::new();
    loop {
        let answer = session
            .read_response()
            .await
            .map_err(|_| Error::Network)?
            .ok_or(Error::Network)?;
        match answer.parsed() {
            Response::MailboxData(MailboxDatum::Search(uids)) => found.extend(uids),
            Response::Done { tag, status, .. } if *tag == id => {
                return match status {
                    Status::Ok => Ok(found),
                    _ => Err(Error::Protocol),
                };
            }
            _ => {}
        }
    }
}

/// Una vuelta de lectura sobre una conexión ya abierta.
pub async fn read<S>(stream: S, login: &Login, from: Cursor) -> Result<Batch, Error>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + Debug,
{
    let mut client = async_imap::Client::new(stream);
    client
        .read_response()
        .await
        .map_err(|_| Error::Network)?
        .ok_or(Error::Network)?;
    let mut session = client
        .login(&login.address, &login.password)
        .await
        .map_err(|(e, _)| match e {
            ImapError::No(_) | ImapError::Validate(_) => Error::Login,
            e => e.into(),
        })?;
    let inbox = session.examine("INBOX").await?;
    let validity = inbox.uid_validity.ok_or(Error::Protocol)?;
    // Hasta aquí llega esta vuelta: lo que entre mientras tanto se lee en la siguiente.
    let end = inbox.uid_next.ok_or(Error::Protocol)?.saturating_sub(1);
    let start = if validity == from.validity {
        from.last_uid
    } else {
        0
    };
    let mut last_uid = end.max(start);
    let mut mails = Vec::new();
    if end > start {
        // Solo lo de Treatwell y reciente: si alguien conecta su buzón personal, el resto ni se pide.
        let since = (Utc::now() - chrono::Duration::days(30)).format("%d-%b-%Y");
        let found = search(
            &mut session,
            &format!(
                "UID SEARCH UID {}:{end} SINCE {since} FROM \"treatwell\"",
                start + 1
            ),
        )
        .await?;
        let mut uids: Vec<u32> = found
            .into_iter()
            .filter(|u| (start + 1..=end).contains(u))
            .collect();
        uids.sort_unstable();
        if uids.len() > MAX_PER_ROUND {
            uids.truncate(MAX_PER_ROUND);
            last_uid = uids[MAX_PER_ROUND - 1];
        }
        if !uids.is_empty() {
            let set: Vec<String> = uids.iter().map(u32::to_string).collect();
            let mut answers = session
                .uid_fetch(
                    set.join(","),
                    format!("(UID INTERNALDATE BODY.PEEK[HEADER]<0.{MAX_HEADER}>)"),
                )
                .await?;
            while let Some(f) = answers.next().await {
                let f = f?;
                let (Some(uid), Some(head)) = (f.uid, f.header()) else {
                    continue;
                };
                if !uids.contains(&uid) || mails.iter().any(|m: &Mail| m.uid == uid) {
                    continue;
                }
                mails.push(Mail {
                    uid,
                    message_id: origin::message_id(head),
                    received_at: f.internal_date().map_or_else(Utc::now, |d| d.to_utc()),
                    // Cortada a la mitad no se puede juzgar.
                    origin: if head.len() < MAX_HEADER {
                        origin(head)
                    } else {
                        Origin::unknown()
                    },
                });
            }
        }
        // Si falta alguno, no se avanza: mejor releer que perder una reserva sin avisar.
        if mails.len() != uids.len() {
            return Err(Error::Protocol);
        }
        mails.sort_by_key(|m| m.uid);
    }
    let _ = session.logout().await;
    Ok(Batch {
        cursor: Cursor { validity, last_uid },
        mails,
    })
}
