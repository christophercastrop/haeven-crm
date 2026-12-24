//! Lo que depende del PC: uso desde el móvil, arranque con Windows y avisos de cita.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use haeven_core::visits::SoonAppointment;
use haeven_core::{Error, Result, Store};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{Auth, FromPc};
use crate::{ApiError, App, Body, blocking};

pub(crate) const LAN: &str = "lan";
const NOTICES: &str = "avisos";
const NOTICE_MINUTES: i64 = 10;

/// Funciones de la app de escritorio que Ajustes puede cambiar.
pub trait Desktop: Send + Sync {
    fn autostart(&self) -> Result<bool>;
    fn set_autostart(&self, on: bool) -> Result<()>;
}

fn notices_on(s: &Store) -> Result<bool> {
    Ok(s.setting(NOTICES)?.as_deref() != Some("0"))
}

/// Direcciones IPv4 privadas del PC, primero la de la red por la que sale a internet.
fn addresses() -> Vec<Ipv4Addr> {
    // «Conectar» un socket UDP no envía nada: solo pregunta al sistema qué interfaz usaría.
    let main = UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect("8.8.8.8:53").and_then(|_| s.local_addr()))
        .ok()
        .map(|a| a.ip());
    let mut v: Vec<Ipv4Addr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if ip.is_private() => Some(ip),
            _ => None,
        })
        .collect();
    v.sort_by_key(|ip| (Some(IpAddr::V4(*ip)) != main, *ip));
    v.dedup();
    v
}

/// QR como trazo SVG de un cuadrado de `size` unidades. Solo lleva la dirección: no da acceso a nada.
fn qr(url: &str) -> Result<Value> {
    let code = qrcode::QrCode::new(url).map_err(Error::internal)?;
    let size = code.width();
    let path: String = code
        .to_colors()
        .iter()
        .enumerate()
        .filter(|(_, c)| **c == qrcode::Color::Dark)
        .map(|(i, _)| format!("M{} {}h1v1h-1z", i % size, i / size))
        .collect();
    Ok(json!({ "url": url, "size": size, "path": path }))
}

pub(crate) async fn status(
    State(app): State<App>,
    Auth(actor): Auth,
) -> std::result::Result<Json<Value>, ApiError> {
    let a = app.clone();
    let notices = app
        .with(move |s| {
            s.require_owner(&actor)?;
            notices_on(s)
        })
        .await?;
    let v = blocking(move || {
        let links = addresses()
            .into_iter()
            .map(|ip| qr(&format!("http://{ip}:{}", a.config.port)))
            .collect::<Result<Vec<_>>>()?;
        let desktop = match &a.config.desktop {
            Some(d) => json!({ "autostart": d.autostart()?, "notices": notices }),
            None => Value::Null,
        };
        Ok(json!({ "lan": a.lan.load(Ordering::Relaxed), "links": links, "desktop": desktop }))
    })
    .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Change {
    lan: Option<bool>,
    autostart: Option<bool>,
    notices: Option<bool>,
}

pub(crate) async fn update(
    State(app): State<App>,
    _: FromPc,
    Auth(actor): Auth,
    Body(b): Body<Change>,
) -> std::result::Result<Json<Value>, ApiError> {
    let (a, who) = (app.clone(), actor.clone());
    app.with(move |s| {
        s.require_owner(&who)?;
        if let Some(on) = b.lan {
            // Al apagar, primero se corta; al encender, primero se guarda.
            if !on {
                a.lan.store(false, Ordering::Relaxed);
            }
            s.set_setting(LAN, if on { "1" } else { "0" })?;
            a.lan.store(on, Ordering::Relaxed);
        }
        if let Some(on) = b.notices {
            s.set_setting(NOTICES, if on { "1" } else { "0" })?;
        }
        if let (Some(on), Some(d)) = (b.autostart, &a.config.desktop) {
            d.set_autostart(on)?;
        }
        Ok(())
    })
    .await?;
    status(State(app), Auth(actor)).await
}

pub struct Notice {
    pub time: String,
    pub name: String,
}

/// Recuerda qué se ha avisado. Una cita cambiada de hora vuelve a avisar.
#[derive(Default)]
struct Seen(HashSet<(i64, String)>);

impl Seen {
    fn fresh(&mut self, soon: Vec<SoonAppointment>) -> Vec<Notice> {
        let now: HashSet<_> = soon.iter().map(|a| (a.id, a.starts_at.clone())).collect();
        self.0.retain(|k| now.contains(k));
        soon.into_iter()
            .filter(|a| self.0.insert((a.id, a.starts_at.clone())))
            .map(|a| Notice {
                time: a.time,
                name: a.name,
            })
            .collect()
    }
}

/// Avisa poco antes de cada cita. Mira la hora real cada vez: un PC que despierta tarde no avisa de lo pasado.
pub fn spawn_notices(app: App, show: impl Fn(Notice) + Send + 'static) {
    tokio::spawn(async move {
        let mut seen = Seen::default();
        loop {
            match app
                .with(|s| {
                    if notices_on(s)? {
                        s.starting_soon(NOTICE_MINUTES)
                    } else {
                        Ok(Vec::new())
                    }
                })
                .await
            {
                Ok(soon) => seen.fresh(soon).into_iter().for_each(&show),
                Err(e) => tracing::error!("avisos: {}", e.message()),
            }
            tokio::time::sleep(Duration::from_secs(20)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avisa_una_vez_por_cita_y_hora() {
        let a = |id, at: &str| SoonAppointment {
            id,
            starts_at: at.into(),
            time: "10:00".into(),
            name: "X".into(),
        };
        let mut seen = Seen::default();
        assert_eq!(seen.fresh(vec![a(1, "t1")]).len(), 1);
        assert_eq!(seen.fresh(vec![a(1, "t1"), a(2, "t1")]).len(), 1);
        assert_eq!(
            seen.fresh(vec![a(1, "t2"), a(2, "t1")]).len(),
            1,
            "cambio de hora"
        );
        assert_eq!(seen.fresh(vec![a(1, "t2"), a(2, "t1")]).len(), 0);
    }

    #[test]
    fn el_qr_se_dibuja_entero() {
        let v = qr("http://192.168.1.10:4600").unwrap();
        let n = v["size"].as_u64().unwrap();
        // Esquina de los tres cuadrados grandes.
        for (x, y) in [(0, 0), (n - 7, 0), (0, n - 7)] {
            assert!(
                v["path"]
                    .as_str()
                    .unwrap()
                    .contains(&format!("M{x} {y}h1v1h-1z"))
            );
        }
    }
}
