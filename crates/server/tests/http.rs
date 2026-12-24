//! Controles de red y sesión contra el router real, como lo llamaría un navegador (o un atacante).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, Response, StatusCode};
use haeven_core::Store;
use haeven_server::mailbox::{Batch, Cursor, Fetching, Login, Mail, Origin, Source};
use haeven_server::{App, Config, Desktop, Secrets, router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

const PC: &str = "127.0.0.1:50000";
const MOVIL: &str = "192.168.1.50:50000";
const PIN: &str = "482915";
const PIN2: &str = "739164";

#[derive(Default)]
struct Mem(Mutex<Option<String>>, Mutex<Option<String>>);
impl Secrets for Mem {
    fn passphrase(&self) -> haeven_core::Result<Option<String>> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn set_passphrase(&self, v: &str) -> haeven_core::Result<()> {
        *self.0.lock().unwrap() = Some(v.into());
        Ok(())
    }
    fn mail_password(&self) -> haeven_core::Result<Option<String>> {
        Ok(self.1.lock().unwrap().clone())
    }
    fn set_mail_password(&self, v: Option<&str>) -> haeven_core::Result<()> {
        *self.1.lock().unwrap() = v.map(Into::into);
        Ok(())
    }
}

/// Gmail de mentira: un buzón con tantos correos como diga el número. Anota cada intento de entrar.
#[derive(Default)]
struct Buzon {
    mails: Mutex<u32>,
    logins: Mutex<Vec<String>>,
}
const CLAVE: &str = "abcdefghijklmnop";
impl Source for Buzon {
    fn fetch<'a>(&'a self, login: &'a Login, from: Cursor) -> Fetching<'a> {
        Box::pin(async move {
            self.logins
                .lock()
                .unwrap()
                .push(format!("{} {}", login.address, login.password));
            if login.password != CLAVE {
                return Err(haeven_server::mailbox::Error::Login);
            }
            let last_uid = *self.mails.lock().unwrap();
            let mails = (from.last_uid + 1..=last_uid)
                .map(|uid| Mail {
                    uid,
                    message_id: format!("<{uid}>"),
                    received_at: chrono::DateTime::from_timestamp(4_000_000_000, 0).unwrap(),
                    origin: Origin {
                        trusted: uid != 2,
                        signer: if uid == 2 { "malo.com" } else { "treatwell.es" }.into(),
                    },
                })
                .collect();
            Ok(Batch {
                cursor: Cursor {
                    validity: 1,
                    last_uid,
                },
                mails,
            })
        })
    }
}

#[derive(Default)]
struct Pc(Mutex<bool>);
impl Desktop for Pc {
    fn autostart(&self) -> haeven_core::Result<bool> {
        Ok(*self.0.lock().unwrap())
    }
    fn set_autostart(&self, on: bool) -> haeven_core::Result<()> {
        *self.0.lock().unwrap() = on;
        Ok(())
    }
}

struct Web {
    dir: tempfile::TempDir,
    r: Router,
    secrets: Arc<Mem>,
    mail: Arc<Buzon>,
}

struct Req<'a> {
    from: &'a str,
    cookie: &'a str,
    host: &'a str,
    origin: Option<&'a str>,
    header: bool,
}
const OK: Req = Req {
    from: MOVIL,
    cookie: "",
    host: "192.168.1.10:4600",
    origin: None,
    header: true,
};

impl Web {
    /// Con el uso desde el móvil encendido. `nueva` es como queda recién instalada.
    fn new() -> Self {
        Self::with(|s| s.set_setting("lan", "1").unwrap())
    }
    fn nueva() -> Self {
        Self::with(|_| ())
    }
    fn with(f: impl FnOnce(&Store)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        f(&store);
        let secrets = Arc::new(Mem::default());
        let mail = Arc::new(Buzon::default());
        let config = Config {
            mail: mail.clone(),
            web_dir: None,
            secrets: secrets.clone(),
            port: 4600,
            desktop: Some(Arc::new(Pc::default())),
        };
        Web {
            dir,
            r: router(App::new(store, config)),
            secrets,
            mail,
        }
    }

    async fn raw(
        &self,
        q: &Req<'_>,
        method: &str,
        path: &str,
        ctype: &str,
        body: Vec<u8>,
    ) -> Response<Body> {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("host", q.host)
            .header("content-type", ctype);
        if q.header {
            b = b.header("x-haeven", "1");
        }
        if let Some(o) = q.origin {
            b = b.header("origin", o);
        }
        if !q.cookie.is_empty() {
            b = b.header("cookie", q.cookie);
        }
        let mut req = b.body(Body::from(body)).unwrap();
        if !q.from.is_empty() {
            req.extensions_mut()
                .insert(ConnectInfo(q.from.parse::<SocketAddr>().unwrap()));
        }
        self.r.clone().oneshot(req).await.unwrap()
    }

    async fn call(
        &self,
        q: &Req<'_>,
        method: &str,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let res = self
            .raw(
                q,
                method,
                path,
                "application/json",
                if body.is_null() {
                    vec![]
                } else {
                    body.to_string().into()
                },
            )
            .await;
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// Cookie de sesión tras una respuesta correcta.
    async fn session(&self, from: &str, path: &str, body: Value) -> String {
        let res = self
            .raw(
                &Req { from, ..OK },
                "POST",
                path,
                "application/json",
                body.to_string().into(),
            )
            .await;
        assert_eq!(res.status(), 200);
        let c = res.headers()["set-cookie"].to_str().unwrap().to_owned();
        assert!(
            c.contains("HttpOnly") && c.contains("SameSite=Strict"),
            "{c}"
        );
        c.split(';').next().unwrap().to_owned()
    }

    async fn setup(&self) -> String {
        self.session(
            PC,
            "/api/auth/setup",
            json!({ "name": "Dueño", "pin": PIN }),
        )
        .await
    }
    async fn barber(&self, owner: &str) -> (i64, String) {
        let (_, v) = self
            .call(
                &Req {
                    cookie: owner,
                    ..OK
                },
                "POST",
                "/api/users",
                json!({ "name": "Ana", "pin": PIN2 }),
            )
            .await;
        let id = v["id"].as_i64().unwrap();
        (
            id,
            self.session(
                MOVIL,
                "/api/auth/login",
                json!({ "userId": id, "pin": PIN2 }),
            )
            .await,
        )
    }
}

const PRIVATE: &[(&str, &str)] = &[
    ("GET", "/api/auth/me"),
    ("GET", "/api/meta"),
    ("GET", "/api/agenda"),
    ("POST", "/api/appointments"),
    ("PATCH", "/api/appointments/1"),
    ("GET", "/api/clients"),
    ("POST", "/api/clients"),
    ("GET", "/api/clients/1"),
    ("PATCH", "/api/clients/1"),
    ("DELETE", "/api/clients/1"),
    ("PUT", "/api/clients/1/traits"),
    ("PUT", "/api/clients/1/consents/photos"),
    ("POST", "/api/clients/1/visits"),
    ("POST", "/api/clients/1/topics/done"),
    ("PUT", "/api/visits/1"),
    ("DELETE", "/api/visits/1"),
    ("POST", "/api/clients/1/photos"),
    ("GET", "/api/clients/1/export"),
    ("GET", "/api/photos/1"),
    ("DELETE", "/api/photos/1"),
    ("GET", "/api/users"),
    ("POST", "/api/users"),
    ("PATCH", "/api/users/1"),
    ("GET", "/api/services"),
    ("PATCH", "/api/services/1"),
    ("POST", "/api/services/import"),
    ("POST", "/api/services/example"),
    ("GET", "/api/audit"),
    ("GET", "/api/backup"),
    ("POST", "/api/backup"),
    ("POST", "/api/backup/check"),
    ("POST", "/api/backup/passphrase"),
    ("PUT", "/api/backup/folder"),
    ("GET", "/api/device"),
    ("PUT", "/api/device"),
    ("GET", "/api/mail"),
    ("POST", "/api/mail"),
    ("DELETE", "/api/mail"),
    ("POST", "/api/mail/check"),
];
const PUBLIC: &[&str] = &[
    "/auth/start",
    "/auth/setup",
    "/auth/login",
    "/auth/logout",
    "/backup/recover",
];

#[tokio::test]
async fn sin_sesion_todo_responde_401() {
    let w = Web::new();
    w.setup().await;
    for cookie in ["", "haeven_session=inventada", "otra_haeven_session=x"] {
        for (m, p) in PRIVATE {
            let (s, _) = w
                .call(
                    &Req {
                        from: PC,
                        cookie,
                        ..OK
                    },
                    m,
                    p,
                    Value::Null,
                )
                .await;
            assert_eq!(s, 401, "{m} {p}");
        }
    }
}

/// Una ruta nueva que no esté en la lista de arriba hace fallar este test.
#[test]
fn la_lista_de_rutas_esta_completa() {
    let src = include_str!("../src/routes.rs");
    let routes: Vec<&str> = src
        .split(".route(\"")
        .skip(1)
        .map(|r| r.split('"').next().unwrap())
        .collect();
    assert!(routes.len() > 20);
    for r in routes {
        let concrete = format!("/api{}", r.replace("{id}", "1").replace("{kind}", "photos"));
        assert!(
            PUBLIC.contains(&r) || PRIVATE.iter().any(|(_, p)| *p == concrete),
            "falta {r}"
        );
    }
}

#[tokio::test]
async fn el_barbero_no_entra_en_rutas_del_responsable() {
    let w = Web::new();
    let owner = w.setup().await;
    let (id, ana) = w.barber(&owner).await;
    let q = Req {
        from: PC,
        cookie: &ana,
        ..OK
    };
    let me = format!("/api/users/{id}");
    for (m, p, b) in [
        ("GET", "/api/clients", Value::Null),
        ("GET", "/api/users", Value::Null),
        ("POST", "/api/users", json!({ "name": "X", "pin": PIN })),
        ("PATCH", &me, json!({ "active": true })),
        ("GET", "/api/services", Value::Null),
        ("PATCH", "/api/services/1", json!({ "active": false })),
        ("POST", "/api/services/import", json!([])),
        ("POST", "/api/services/example", Value::Null),
        ("GET", "/api/audit", Value::Null),
        ("GET", "/api/backup", Value::Null),
        ("POST", "/api/backup", Value::Null),
        ("POST", "/api/backup/check", Value::Null),
        ("POST", "/api/backup/passphrase", Value::Null),
        ("PUT", "/api/backup/folder", json!({ "path": "/tmp" })),
        ("GET", "/api/device", Value::Null),
        ("PUT", "/api/device", json!({ "lan": true })),
        ("GET", "/api/mail", Value::Null),
        (
            "POST",
            "/api/mail",
            json!({ "address": "a@gmail.com", "password": CLAVE }),
        ),
        ("DELETE", "/api/mail", Value::Null),
        ("POST", "/api/mail/check", Value::Null),
        ("GET", "/api/clients/1/export", Value::Null),
        ("DELETE", "/api/clients/1", Value::Null),
        ("DELETE", "/api/visits/1", Value::Null),
    ] {
        assert_eq!(w.call(&q, m, p, b).await.0, 403, "{m} {p}");
    }
}

#[tokio::test]
async fn configurar_y_ver_la_frase_solo_desde_el_pc() {
    let w = Web::new();
    let b = json!({ "name": "Intruso", "pin": PIN });
    assert_eq!(
        w.call(&OK, "POST", "/api/auth/setup", b.clone()).await.0,
        403
    );
    let owner = w.setup().await;
    assert_eq!(
        w.call(&Req { from: PC, ..OK }, "POST", "/api/auth/setup", b)
            .await
            .0,
        409
    );
    let phone = Req {
        cookie: &owner,
        ..OK
    };
    let pc = Req {
        from: PC,
        cookie: &owner,
        ..OK
    };
    assert_eq!(
        w.call(&phone, "POST", "/api/backup/passphrase", Value::Null)
            .await
            .0,
        403
    );
    assert_eq!(
        w.call(
            &phone,
            "PUT",
            "/api/backup/folder",
            json!({ "path": "/tmp" })
        )
        .await
        .0,
        403
    );
    let (s, v) = w
        .call(&pc, "POST", "/api/backup/passphrase", Value::Null)
        .await;
    assert_eq!(
        (s.as_u16(), v["passphrase"].as_str().unwrap().len()),
        (200, 29)
    );
    assert_eq!(
        w.call(&pc, "POST", "/api/backup/passphrase", Value::Null)
            .await
            .1,
        v,
        "no debe cambiar al volver a verla"
    );
}

#[tokio::test]
async fn copia_y_comprobacion_por_la_api() {
    let w = Web::new();
    let owner = w.setup().await;
    let pc = Req {
        from: PC,
        cookie: &owner,
        ..OK
    };
    assert_eq!(
        w.call(&pc, "POST", "/api/backup", Value::Null).await.0,
        409,
        "sin frase no hay copia"
    );
    w.call(&pc, "POST", "/api/backup/passphrase", Value::Null)
        .await;
    let (s, v) = w.call(&pc, "POST", "/api/backup", Value::Null).await;
    assert_eq!(
        (s.as_u16(), &v["count"], &v["error"], &v["sameDisk"]),
        (200, &json!(1), &Value::Null, &json!(true))
    );
    let (s, v) = w.call(&pc, "POST", "/api/backup/check", Value::Null).await;
    assert_eq!((s.as_u16(), &v["missingPhotos"]), (200, &json!(0)));
    assert_eq!(
        w.call(
            &pc,
            "PUT",
            "/api/backup/folder",
            json!({ "path": "relativa" })
        )
        .await
        .0,
        422
    );
}

#[tokio::test]
async fn solo_red_local() {
    let w = Web::new();
    for from in [
        "8.8.8.8:1",
        "[2001:db8::1]:1",
        "[::ffff:8.8.8.8]:1",
        "172.32.0.1:1",
        "",
    ] {
        assert_eq!(
            w.call(&Req { from, ..OK }, "GET", "/api/auth/start", Value::Null)
                .await
                .0,
            403,
            "{from}"
        );
    }
    for from in [
        PC,
        MOVIL,
        "10.0.0.2:1",
        "172.16.0.1:1",
        "[::1]:1",
        "[fd00::1]:1",
        "[::ffff:192.168.1.5]:1",
    ] {
        assert_eq!(
            w.call(&Req { from, ..OK }, "GET", "/api/auth/start", Value::Null)
                .await
                .0,
            200,
            "{from}"
        );
    }
}

#[tokio::test]
async fn otra_web_no_puede_actuar_en_nombre_del_usuario() {
    let w = Web::new();
    let owner = w.setup().await;
    let base = Req {
        cookie: &owner,
        ..OK
    };
    let go = async |q: Req<'_>| {
        w.call(
            &q,
            "POST",
            "/api/clients",
            json!({ "client": { "firstName": "X" } }),
        )
        .await
        .0
        .as_u16()
    };
    assert_eq!(
        go(Req {
            header: false,
            ..base
        })
        .await,
        403
    );
    for o in [
        "http://malo.example",
        "null",
        "https://192.168.1.10:4600",
        "http://192.168.1.10:9999",
    ] {
        assert_eq!(
            go(Req {
                origin: Some(o),
                ..base
            })
            .await,
            403,
            "{o}"
        );
    }
    assert_eq!(
        go(Req {
            origin: Some("http://192.168.1.10:4600"),
            ..base
        })
        .await,
        200
    );
    // DNS rebinding: Origin y Host coinciden, pero son un dominio.
    for host in [
        "malo.example:4600",
        "localhost.malo.example",
        "",
        "192.168.1.10.malo.example",
    ] {
        let origin = format!("http://{host}");
        assert_eq!(
            go(Req {
                host,
                origin: Some(&origin),
                ..base
            })
            .await,
            403,
            "{host}"
        );
        assert_eq!(
            w.call(&Req { host, ..base }, "GET", "/api/clients", Value::Null)
                .await
                .0,
            403,
            "{host}"
        );
    }
}

#[tokio::test]
async fn bloqueo_tras_cinco_pin_incorrectos() {
    let w = Web::new();
    w.setup().await;
    let go = async |from: &str, pin: &str| {
        w.call(
            &Req { from, ..OK },
            "POST",
            "/api/auth/login",
            json!({ "userId": 1, "pin": pin }),
        )
        .await
        .0
        .as_u16()
    };
    // A la vez, para comprobar que no se cuela ninguno de más.
    let (a, b, c, d, e, f, g) = tokio::join!(
        go(MOVIL, "111112"),
        go(MOVIL, "111113"),
        go(MOVIL, "111114"),
        go(MOVIL, "111115"),
        go(MOVIL, "111116"),
        go(MOVIL, "111117"),
        go(MOVIL, "111118")
    );
    let all = [a, b, c, d, e, f, g];
    assert_eq!(
        (
            all.iter().filter(|s| **s == 401).count(),
            all.iter().filter(|s| **s == 429).count()
        ),
        (5, 2)
    );
    assert_eq!(go(MOVIL, PIN).await, 429, "ni con el correcto");
    assert_eq!(go("192.168.1.51:1", PIN).await, 429, "ni desde otro móvil");
    assert_eq!(
        go(PC, PIN).await,
        200,
        "el PC no queda bloqueado por el WiFi"
    );
}

#[tokio::test]
async fn un_pin_propio_no_recupera_intentos_contra_otros() {
    let w = Web::new();
    let owner = w.setup().await;
    let (ana, _) = w.barber(&owner).await;
    let mut codes = vec![];
    for _ in 0..6 {
        codes.push(
            w.call(
                &OK,
                "POST",
                "/api/auth/login",
                json!({ "userId": 1, "pin": "111112" }),
            )
            .await
            .0
            .as_u16(),
        );
        w.call(
            &OK,
            "POST",
            "/api/auth/login",
            json!({ "userId": ana, "pin": PIN2 }),
        )
        .await;
    }
    assert_eq!(codes, [401, 401, 401, 401, 401, 429]);
}

#[tokio::test]
async fn pin_debil_o_mal_formado() {
    let w = Web::new();
    let pc = Req { from: PC, ..OK };
    for pin in ["1234", "111111", "123456", "987654", "12345a", "4829151"] {
        assert_eq!(
            w.call(
                &pc,
                "POST",
                "/api/auth/setup",
                json!({ "name": "D", "pin": pin })
            )
            .await
            .0,
            422,
            "{pin}"
        );
    }
}

#[tokio::test]
async fn salir_cierra_la_sesion_en_el_servidor() {
    let w = Web::new();
    let owner = w.setup().await;
    let q = Req {
        cookie: &owner,
        ..OK
    };
    assert_eq!(w.call(&q, "GET", "/api/auth/me", Value::Null).await.0, 200);
    assert_eq!(
        w.call(&q, "POST", "/api/auth/logout", Value::Null).await.0,
        204
    );
    assert_eq!(w.call(&q, "GET", "/api/auth/me", Value::Null).await.0, 401);
}

#[tokio::test]
async fn subir_y_ver_una_foto() {
    let w = Web::new();
    let owner = w.setup().await;
    let q = Req {
        cookie: &owner,
        ..OK
    };
    let (_, c) = w
        .call(
            &q,
            "POST",
            "/api/clients",
            json!({ "client": { "firstName": "Marc" }, "consents": { "photos": true } }),
        )
        .await;
    let mut jpg = Vec::new();
    image::RgbImage::new(8, 8)
        .write_to(
            &mut std::io::Cursor::new(&mut jpg),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
    let up = async |data: &[u8]| {
        let mut b = b"--B\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"../../x.jpg\"\r\n\r\n".to_vec();
        b.extend(data);
        b.extend(b"\r\n--B--\r\n");
        let res = w
            .raw(
                &q,
                "POST",
                &format!("/api/clients/{}/photos", c["id"]),
                "multipart/form-data; boundary=B",
                b,
            )
            .await;
        (
            res.status(),
            serde_json::from_slice::<Value>(&res.into_body().collect().await.unwrap().to_bytes())
                .unwrap(),
        )
    };
    let (s, p) = up(&jpg).await;
    assert_eq!(s, 200, "{p}");
    assert_eq!(up(b"<script>").await.0, 422);
    assert_eq!(up(&vec![0; 21 * 1024 * 1024]).await.0, 413);
    let res = w
        .raw(
            &q,
            "GET",
            &format!("/api/photos/{}?size=thumb", p["id"]),
            "",
            vec![],
        )
        .await;
    assert_eq!(
        (
            res.status().as_u16(),
            &res.headers()["content-type"],
            &res.headers()["cache-control"]
        ),
        (
            200,
            &"image/jpeg".parse().unwrap(),
            &"no-store".parse().unwrap()
        )
    );
}

#[tokio::test]
async fn los_campos_desconocidos_se_rechazan() {
    let w = Web::new();
    let owner = w.setup().await;
    let b = json!({ "client": { "firstName": "X", "createdBy": 99 } });
    let (s, v) = w
        .call(
            &Req {
                cookie: &owner,
                ..OK
            },
            "POST",
            "/api/clients",
            b,
        )
        .await;
    assert_eq!((s.as_u16(), v["error"].is_string()), (422, true));
}

#[tokio::test]
async fn recien_instalada_no_responde_al_movil() {
    let w = Web::nueva();
    let owner = w.setup().await;
    let (pc, movil) = (
        Req {
            from: PC,
            cookie: &owner,
            ..OK
        },
        Req {
            cookie: &owner,
            ..OK
        },
    );
    for (m, p) in PRIVATE.iter().copied().chain([
        ("GET", "/api/auth/start"),
        ("POST", "/api/auth/login"),
        ("POST", "/api/backup/recover"),
        ("GET", "/"),
    ]) {
        assert_eq!(w.call(&movil, m, p, Value::Null).await.0, 403, "{m} {p}");
    }
    let set =
        async |q: &Req<'_>, on: bool| w.call(q, "PUT", "/api/device", json!({ "lan": on })).await;
    let (s, v) = set(&pc, true).await;
    assert_eq!((s.as_u16(), &v["lan"]), (200, &json!(true)));
    assert_eq!(
        w.call(&movil, "GET", "/api/auth/me", Value::Null).await.0,
        200
    );
    assert_eq!(
        set(&movil, false).await.0,
        403,
        "solo se cambia desde el PC"
    );
    set(&pc, false).await;
    assert_eq!(
        w.call(&movil, "GET", "/api/auth/me", Value::Null).await.0,
        403,
        "apagarlo corta al instante"
    );
    // El ajuste sobrevive a un reinicio.
    set(&pc, true).await;
    assert_eq!(
        Store::open(w.dir.path())
            .unwrap()
            .setting("lan")
            .unwrap()
            .as_deref(),
        Some("1")
    );
}

#[tokio::test]
async fn ajustes_del_pc() {
    let w = Web::new();
    let owner = w.setup().await;
    let pc = Req {
        from: PC,
        cookie: &owner,
        ..OK
    };
    let (_, v) = w.call(&pc, "GET", "/api/device", Value::Null).await;
    assert_eq!(v["desktop"], json!({ "autostart": false, "notices": true }));
    let (_, v) = w
        .call(
            &pc,
            "PUT",
            "/api/device",
            json!({ "autostart": true, "notices": false }),
        )
        .await;
    assert_eq!(
        (&v["desktop"], &v["lan"]),
        (
            &json!({ "autostart": true, "notices": false }),
            &json!(true)
        )
    );
}

#[tokio::test]
async fn en_el_pc_la_sesion_acaba_al_cerrar_la_app() {
    let w = Web::new();
    w.setup().await;
    let cookie = async |from: &str| {
        let res = w
            .raw(
                &Req { from, ..OK },
                "POST",
                "/api/auth/login",
                "application/json",
                json!({ "userId": 1, "pin": PIN }).to_string().into(),
            )
            .await;
        res.headers()["set-cookie"].to_str().unwrap().to_owned()
    };
    assert!(!cookie(PC).await.contains("Max-Age"));
    assert!(cookie(MOVIL).await.contains("Max-Age=43200"));
}

#[tokio::test]
async fn recuperar_una_copia_en_un_pc_nuevo() {
    // PC antiguo, con un cliente y su foto.
    let old = Web::new();
    let owner = old.setup().await;
    let pc = Req {
        from: PC,
        cookie: &owner,
        ..OK
    };
    let (_, c) = old
        .call(
            &pc,
            "POST",
            "/api/clients",
            json!({ "client": { "firstName": "Marc" }, "consents": { "photos": true } }),
        )
        .await;
    let mut jpg = Vec::new();
    image::RgbImage::new(8, 8)
        .write_to(
            &mut std::io::Cursor::new(&mut jpg),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
    let form = |parts: &[(&str, &[u8])]| {
        let mut b = Vec::new();
        for (n, d) in parts {
            b.extend(
                format!(
                    "--B\r\nContent-Disposition: form-data; name=\"{n}\"; filename=\"x\"\r\n\r\n"
                )
                .bytes(),
            );
            b.extend(*d);
            b.extend(b"\r\n");
        }
        b.extend(b"--B--\r\n");
        b
    };
    const M: &str = "multipart/form-data; boundary=B";
    assert_eq!(
        old.raw(
            &pc,
            "POST",
            &format!("/api/clients/{}/photos", c["id"]),
            M,
            form(&[("photo", &jpg)])
        )
        .await
        .status(),
        200
    );
    let phrase = old
        .call(&pc, "POST", "/api/backup/passphrase", Value::Null)
        .await
        .1["passphrase"]
        .as_str()
        .unwrap()
        .to_owned();
    old.call(&pc, "POST", "/api/backup", Value::Null).await;
    let file = std::fs::read(
        std::fs::read_dir(old.dir.path().join("copias"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path(),
    )
    .unwrap();

    let new = Web::new();
    let go = async |from: &str, phrase: &str, file: &[u8]| {
        new.raw(
            &Req { from, ..OK },
            "POST",
            "/api/backup/recover",
            M,
            form(&[("phrase", phrase.as_bytes()), ("file", file)]),
        )
        .await
        .status()
        .as_u16()
    };
    let left = || {
        std::fs::read_dir(new.dir.path())
            .unwrap()
            .filter(|e| {
                let n = e.as_ref().unwrap().file_name().into_string().unwrap();
                n.starts_with("subida-") || n.starts_with("recuperar-")
            })
            .count()
    };
    assert_eq!(go(MOVIL, &phrase, &file).await, 403);
    assert_eq!(go(PC, "otra-frase", &file).await, 422);
    assert_eq!(go(PC, &phrase, &file[..file.len() - 20]).await, 422);
    assert_eq!(go(PC, &phrase, b"nada").await, 422);
    let start = async || {
        new.call(
            &Req { from: PC, ..OK },
            "GET",
            "/api/auth/start",
            Value::Null,
        )
        .await
        .1["needsSetup"]
            .clone()
    };
    assert_eq!(
        (start().await, new.secrets.passphrase().unwrap(), left()),
        (json!(true), None, 0),
        "un fallo no deja rastro"
    );

    assert_eq!(go(PC, &phrase.to_uppercase(), &file).await, 200);
    assert_eq!(
        (start().await, new.secrets.passphrase().unwrap(), left()),
        (json!(false), Some(phrase.clone()), 0)
    );
    assert_eq!(
        new.call(&pc, "GET", "/api/auth/me", Value::Null).await.0,
        401,
        "las sesiones del PC antiguo no valen"
    );
    let cookie = new
        .session(PC, "/api/auth/login", json!({ "userId": 1, "pin": PIN }))
        .await;
    let q = Req {
        from: PC,
        cookie: &cookie,
        ..OK
    };
    let (_, v) = new
        .call(&q, "GET", &format!("/api/clients/{}", c["id"]), Value::Null)
        .await;
    assert_eq!(
        (
            &v["client"]["firstName"],
            v["photos"].as_array().unwrap().len()
        ),
        (&json!("Marc"), 1)
    );
    assert_eq!(
        new.raw(
            &q,
            "GET",
            &format!("/api/photos/{}", v["photos"][0]["id"]),
            "",
            vec![]
        )
        .await
        .status(),
        200
    );
    assert_eq!(
        new.call(&q, "POST", "/api/backup", Value::Null).await.0,
        200,
        "las copias siguen"
    );
    // El PC antiguo tenía el móvil encendido; en el nuevo se decide otra vez.
    let movil = new.call(&OK, "GET", "/api/auth/start", Value::Null).await.0;
    let saved = Store::open(new.dir.path()).unwrap().setting("lan").unwrap();
    assert_eq!((movil.as_u16(), saved), (403, None));
    // Ya configurada: no se puede pisar.
    assert_eq!(go(PC, &phrase, &file).await, 409);
}

#[tokio::test]
async fn un_barbero_no_cambia_los_ajustes_del_pc_ni_aunque_reciba_un_error() {
    let w = Web::new();
    let owner = w.setup().await;
    let (_, ana) = w.barber(&owner).await;
    let change = json!({ "lan": false, "autostart": true, "notices": false });
    let q = |cookie| Req {
        from: PC,
        cookie,
        ..OK
    };
    assert_eq!(w.call(&q(&ana), "PUT", "/api/device", change).await.0, 403);
    let (_, v) = w.call(&q(&owner), "GET", "/api/device", Value::Null).await;
    assert_eq!(
        (&v["lan"], &v["desktop"]),
        (
            &json!(true),
            &json!({ "autostart": false, "notices": true })
        )
    );
}

#[tokio::test]
async fn conectar_leer_y_desconectar_el_correo() {
    let w = Web::new();
    let owner = w.setup().await;
    let (_, ana) = w.barber(&owner).await;
    let q = |from, cookie| Req { from, cookie, ..OK };
    let (pc, movil, barber) = (q(PC, &*owner), q(MOVIL, &*owner), q(PC, &*ana));
    let body = |p: &str| json!({ "address": " Citas@Gmail.com ", "password": p });
    *w.mail.mails.lock().unwrap() = 3;

    // Ni el móvil ni un barbero llegan a enviar nada a Gmail, y la contraseña normal tampoco sale del PC.
    for (who, pass, code) in [
        (&movil, CLAVE, 403),
        (&barber, CLAVE, 403),
        (&pc, "Micontraseña1", 422),
        (&pc, "abcd\r\nefghijklmn\"", 422),
    ] {
        assert_eq!(w.call(who, "POST", "/api/mail", body(pass)).await.0, code);
    }
    assert!(w.mail.logins.lock().unwrap().is_empty());

    // Rechazada por Google: no se guarda nada.
    let (s, v) = w
        .call(&pc, "POST", "/api/mail", body("zzzzzzzzzzzzzzzz"))
        .await;
    assert_eq!(s, 422);
    assert!(v["error"].as_str().unwrap().contains("no acepta"));
    assert_eq!(w.secrets.mail_password().unwrap(), None);
    assert!(w.call(&pc, "GET", "/api/mail", Value::Null).await.1["mailbox"].is_null());

    let (s, v) = w
        .call(&pc, "POST", "/api/mail", body("abcd efgh ijkl mnop"))
        .await;
    let m = &v["mailbox"];
    assert_eq!(
        (
            s.as_u16(),
            &m["address"],
            &m["received"],
            &m["rejected"],
            &m["rejectedSigners"]
        ),
        (
            200,
            &json!("citas@gmail.com"),
            &json!(2),
            &json!(1),
            &json!(["malo.com"])
        )
    );
    assert!(!v.to_string().contains(CLAVE), "la contraseña no vuelve");
    *w.mail.mails.lock().unwrap() = 5;
    let (_, v) = w.call(&pc, "POST", "/api/mail/check", Value::Null).await;
    assert_eq!(v["mailbox"]["received"], 4, "solo lo nuevo");

    // Ni en la base de datos ni en las copias.
    for f in ["haeven.db", "haeven.db-wal"] {
        let raw = std::fs::read(w.dir.path().join(f)).unwrap_or_default();
        assert!(!raw.windows(16).any(|x| x == CLAVE.as_bytes()), "{f}");
    }

    // Google la anula: se ve el error y no se pierde lo leído.
    w.secrets.set_mail_password(Some("anulada")).unwrap();
    let (_, v) = w.call(&pc, "POST", "/api/mail/check", Value::Null).await;
    assert!(
        v["mailbox"]["error"]
            .as_str()
            .unwrap()
            .contains("no acepta")
    );
    assert_eq!(v["mailbox"]["received"], 4);

    for who in [&movil, &barber] {
        assert_eq!(w.call(who, "DELETE", "/api/mail", Value::Null).await.0, 403);
        assert_eq!(
            w.call(who, "POST", "/api/mail/check", Value::Null).await.0,
            403
        );
    }
    assert!(w.secrets.mail_password().unwrap().is_some());
    let (_, v) = w.call(&pc, "DELETE", "/api/mail", Value::Null).await;
    assert!(v["mailbox"].is_null());
    assert_eq!(w.secrets.mail_password().unwrap(), None);
    let n = w.mail.logins.lock().unwrap().len();
    w.call(&pc, "POST", "/api/mail/check", Value::Null).await;
    assert_eq!(
        w.mail.logins.lock().unwrap().len(),
        n,
        "desconectado no lee"
    );
}
