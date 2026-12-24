use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{ConnectInfo, FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use haeven_core::users::{SESSION_HOURS, hash_pin, verify_pin};
use haeven_core::{Actor, Error};
use serde::Deserialize;

use crate::guard::is_loopback;
use crate::{ApiError, App, Body, blocking};

const COOKIE: &str = "haeven_session";
const WINDOW: Duration = Duration::from_secs(5 * 60);
const MAX_PER_USER: usize = 5;
const MAX_PER_IP: usize = 15;

#[derive(PartialEq, Eq, Hash, Clone, Copy)]
enum Key {
    /// El PC lleva su propia cuenta: alguien en el WiFi no puede dejar fuera al responsable.
    User {
        id: i64,
        from_pc: bool,
    },
    Ip(IpAddr),
}

/// Intentos de PIN recientes. Se apuntan ANTES de comprobar el PIN: lanzar muchos a la vez no salta el límite.
#[derive(Default)]
pub(crate) struct Attempts(Mutex<HashMap<Key, Vec<Instant>>>);

impl Attempts {
    fn register(&self, user: i64, addr: SocketAddr) -> Result<(), ApiError> {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        map.retain(|_, v| {
            v.retain(|t| now.duration_since(*t) < WINDOW);
            !v.is_empty()
        });
        let keys = [
            (
                Key::User {
                    id: user,
                    from_pc: is_loopback(&addr),
                },
                MAX_PER_USER,
            ),
            (Key::Ip(addr.ip()), MAX_PER_IP),
        ];
        if keys
            .iter()
            .any(|(k, max)| map.get(k).is_some_and(|v| v.len() >= *max))
        {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "Demasiados intentos. Espera 5 minutos.",
            ));
        }
        for (k, _) in keys {
            map.entry(k).or_default().push(now);
        }
        Ok(())
    }

    /// Un acierto limpia la cuenta de esa persona, no la de la IP: con un PIN propio válido no se
    /// recuperan intentos para probar los de otros.
    fn success(&self, user: i64, addr: SocketAddr) {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(&Key::User {
            id: user,
            from_pc: is_loopback(&addr),
        });
        if let Some(v) = map.get_mut(&Key::Ip(addr.ip())) {
            v.pop();
        }
    }
}

fn token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('='))
}

/// Persona con sesión válida. Toda ruta privada lo declara como argumento; sin él no hay a quién autorizar.
pub(crate) struct Auth(pub Actor);

impl FromRequestParts<App> for Auth {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, ApiError> {
        let token = token(&parts.headers)
            .ok_or(Error::Unauthenticated)?
            .to_owned();
        app.with(move |s| s.resolve_session(&token)).await.map(Auth)
    }
}

/// Solo desde el propio PC, no desde un móvil.
pub(crate) struct FromPc;

impl FromRequestParts<App> for FromPc {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, _: &App) -> Result<Self, ApiError> {
        match parts.extensions.get::<ConnectInfo<SocketAddr>>() {
            Some(c) if is_loopback(&c.0) => Ok(FromPc),
            _ => Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "Esto solo se puede hacer desde el PC de la barbería.",
            )),
        }
    }
}

pub(crate) async fn hash(app: &App, pin: String) -> Result<String, ApiError> {
    let _slot = app.pin_slots.acquire().await.map_err(Error::internal)?;
    blocking(move || hash_pin(&pin)).await
}

/// En el PC la sesión acaba al cerrar la app: quien lo encienda después tiene que poner su PIN.
async fn start_session(
    app: &App,
    user: i64,
    hash: String,
    from_pc: bool,
) -> Result<impl IntoResponse + use<>, ApiError> {
    let (token, actor) = app.with(move |s| s.open_session(user, &hash)).await?;
    let mut cookie = format!("{COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/");
    if !from_pc {
        cookie += &format!("; Max-Age={}", SESSION_HOURS * 3600);
    }
    Ok(([(header::SET_COOKIE, cookie)], Json(actor)))
}

/// Antes de entrar: si hay que configurar la app, y los nombres para elegir.
pub(crate) async fn start(State(app): State<App>) -> Result<impl IntoResponse, ApiError> {
    let (setup, users) = app
        .with(|s| Ok((s.needs_setup()?, s.login_names()?)))
        .await?;
    Ok(Json(
        serde_json::json!({ "needsSetup": setup, "users": users }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Setup {
    name: String,
    pin: String,
}

pub(crate) async fn setup(
    State(app): State<App>,
    _: FromPc,
    Body(b): Body<Setup>,
) -> Result<impl IntoResponse, ApiError> {
    let hash = hash(&app, b.pin).await?;
    let h = hash.clone();
    let id = app.with(move |s| s.create_first_owner(&b.name, &h)).await?;
    start_session(&app, id, hash, true).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Login {
    user_id: i64,
    pin: String,
}

pub(crate) async fn login(
    State(app): State<App>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Body(b): Body<Login>,
) -> Result<impl IntoResponse, ApiError> {
    app.attempts.register(b.user_id, addr)?;
    let hash = app.with(move |s| s.pin_hash_of(b.user_id)).await?;
    let verified = {
        let _slot = app.pin_slots.acquire().await.map_err(Error::internal)?;
        blocking(move || {
            Ok(if verify_pin(&b.pin, hash.as_deref()) {
                hash
            } else {
                None
            })
        })
        .await?
    };
    let Some(hash) = verified else {
        app.with(move |s| s.record_failed_login(b.user_id)).await?;
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "PIN incorrecto."));
    };
    app.attempts.success(b.user_id, addr);
    start_session(&app, b.user_id, hash, is_loopback(&addr)).await
}

pub(crate) async fn logout(
    State(app): State<App>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    if let Some(t) = token(&headers).map(str::to_owned) {
        app.with(move |s| s.close_session(&t)).await?;
    }
    Ok((
        [(
            header::SET_COOKIE,
            format!("{COOKIE}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"),
        )],
        StatusCode::NO_CONTENT,
    ))
}

pub(crate) async fn me(Auth(actor): Auth) -> Json<Actor> {
    Json(actor)
}
