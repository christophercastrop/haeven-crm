//! Controles que se aplican a TODA petición, antes de llegar a ninguna ruta.

use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::{ApiError, App};

fn plain(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    }
}

pub(crate) fn is_loopback(addr: &SocketAddr) -> bool {
    plain(addr.ip()).is_loopback()
}

fn is_local(addr: &SocketAddr) -> bool {
    match plain(addr.ip()) {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

/// Solo direcciones IP o `localhost`. Una web externa que apunte su dominio a la IP del PC (DNS rebinding)
/// llega con su propio dominio en `Host` y se rechaza aquí.
fn host_allowed(host: &str) -> bool {
    host.parse::<SocketAddr>().is_ok()
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
            .is_ok()
        || host.split(':').next() == Some("localhost")
}

fn check(
    lan: bool,
    addr: Option<SocketAddr>,
    method: &Method,
    headers: &HeaderMap,
) -> Result<(), &'static str> {
    // Dirección real del socket; nunca X-Forwarded-For, que la escribe quien llama.
    if !addr.is_some_and(|a| is_local(&a)) {
        return Err("Solo se puede entrar desde la red del local.");
    }
    if !lan && !addr.is_some_and(|a| is_loopback(&a)) {
        return Err(
            "El uso desde el móvil está apagado. El responsable lo enciende en Ajustes, en el PC de la barbería.",
        );
    }
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    if !host_allowed(host) {
        return Err("Dirección no permitida.");
    }
    if !matches!(*method, Method::GET | Method::HEAD) {
        if headers.get("x-haeven").is_none_or(|v| v != "1") {
            return Err("Petición no permitida.");
        }
        if let Some(origin) = headers.get(header::ORIGIN) {
            let same = origin
                .to_str()
                .ok()
                .and_then(|o| o.strip_prefix("http://"))
                .is_some_and(|o| o == host);
            if !same {
                return Err("Petición no permitida.");
            }
        }
    }
    Ok(())
}

pub(crate) async fn guard(State(app): State<App>, req: Request, next: Next) -> Response {
    let addr = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0);
    let api = req.uri().path().starts_with("/api/");
    let mut res = match check(
        app.lan.load(std::sync::atomic::Ordering::Relaxed),
        addr,
        req.method(),
        req.headers(),
    ) {
        Ok(()) => next.run(req).await,
        Err(msg) if !api => (StatusCode::FORBIDDEN, msg).into_response(),
        Err(msg) => ApiError::new(StatusCode::FORBIDDEN, msg).into_response(),
    };
    let h = res.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; img-src 'self' blob:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
        ),
    );
    if api {
        // Un móvil compartido no debe conservar fichas ni fotos tras cerrar sesión.
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    res
}
