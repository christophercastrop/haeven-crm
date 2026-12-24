//! Contra un servidor IMAP falso que anota cada orden que recibe.

use std::sync::{Arc, Mutex};

use haeven_mail::{Cursor, Error, Login, connect, read};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

struct Box_ {
    validity: u32,
    next: u32,
    /// (UID, cabeceras)
    mails: Vec<(u32, String)>,
    /// Corta la conexión al recibir esta orden.
    cut: Option<&'static str>,
    /// Responde NO a esta orden.
    refuse: Option<&'static str>,
    /// Un correo que Gmail no llega a devolver.
    missing: Option<u32>,
}

fn head(id: u32) -> String {
    format!(
        "Authentication-Results: mx.google.com; dkim=pass header.i=@treatwell.es\r\nFrom: Treatwell <a@treatwell.es>\r\nMessage-ID: <{id}@treatwell.es>\r\n\r\n"
    )
}

fn inbox(uids: &[u32]) -> Box_ {
    Box_ {
        validity: 7,
        next: uids.iter().max().map_or(1, |m| m + 1),
        mails: uids.iter().map(|u| (*u, head(*u))).collect(),
        cut: None,
        refuse: None,
        missing: None,
    }
}

async fn serve(stream: DuplexStream, b: Box_, log: Arc<Mutex<Vec<String>>>) {
    let (r, mut w) = tokio::io::split(stream);
    let mut lines = BufReader::new(r).lines();
    w.write_all(b"* OK Gimap ready\r\n").await.unwrap();
    while let Ok(Some(line)) = lines.next_line().await {
        let (tag, cmd) = line.split_once(' ').unwrap();
        log.lock().unwrap().push(cmd.to_owned());
        if b.cut.is_some_and(|c| cmd.contains(c)) {
            return;
        }
        let mut out = Vec::new();
        let mut end = "OK done";
        if b.refuse.is_some_and(|c| cmd.contains(c)) {
            end = "NO no";
        } else if cmd.starts_with("LOGIN") {
            if !cmd.contains("abcdefghijklmnop") {
                end = "NO [AUTHENTICATIONFAILED] Invalid credentials";
            }
        } else if cmd.starts_with("EXAMINE") {
            out.extend(
                format!(
                    "* {} EXISTS\r\n* OK [UIDVALIDITY {}] x\r\n* OK [UIDNEXT {}] x\r\n",
                    b.mails.len(),
                    b.validity,
                    b.next
                )
                .bytes(),
            );
        } else if let Some(q) = cmd.strip_prefix("UID SEARCH UID ") {
            let (a, z) = q.split_once(' ').unwrap().0.split_once(':').unwrap();
            let (a, z): (u32, u32) = (a.parse().unwrap(), z.parse().unwrap());
            out.extend(b"* SEARCH");
            for (u, _) in b.mails.iter().filter(|(u, _)| (a..=z).contains(u)) {
                out.extend(format!(" {u}").bytes());
            }
            out.extend(b"\r\n");
        } else if let Some(q) = cmd.strip_prefix("UID FETCH ") {
            let want: Vec<u32> = q
                .split_once(' ')
                .unwrap()
                .0
                .split(',')
                .map(|u| u.parse().unwrap())
                .collect();
            for (i, (u, h)) in b.mails.iter().enumerate() {
                if want.contains(u) && b.missing != Some(*u) {
                    let h = &h[..h.len().min(65536)];
                    out.extend(format!("* {} FETCH (UID {u} INTERNALDATE \"02-Mar-2026 10:00:00 +0100\" BODY[HEADER]<0> {{{}}}\r\n{h})\r\n", i + 1, h.len()).bytes());
                }
            }
        }
        out.extend(format!("{tag} {end}\r\n").bytes());
        if w.write_all(&out).await.is_err() {
            return;
        }
    }
}

async fn run(
    b: Box_,
    pass: &str,
    from: Cursor,
) -> (Result<haeven_mail::Batch, Error>, Vec<String>) {
    let (a, z) = tokio::io::duplex(1 << 16);
    let log = Arc::new(Mutex::new(Vec::new()));
    let t = tokio::spawn(serve(z, b, log.clone()));
    let login = Login {
        address: "citas@gmail.com".into(),
        password: pass.into(),
    };
    let r = read(a, &login, from).await;
    t.await.unwrap();
    let l = log.lock().unwrap().clone();
    (r, l)
}
const PASS: &str = "abcdefghijklmnop";
const NEW: Cursor = Cursor {
    validity: 0,
    last_uid: 0,
};
fn at(validity: u32, last_uid: u32) -> Cursor {
    Cursor { validity, last_uid }
}

#[tokio::test]
async fn lee_solo_lo_nuevo_y_solo_con_ordenes_de_lectura() {
    let (r, log) = run(inbox(&[3, 5]), PASS, NEW).await;
    let b = r.unwrap();
    assert_eq!(b.cursor, at(7, 5));
    assert_eq!(b.mails.iter().map(|m| m.uid).collect::<Vec<_>>(), [3, 5]);
    assert_eq!(b.mails[0].message_id, "<3@treatwell.es>");
    assert_eq!(
        b.mails[0].received_at.to_rfc3339(),
        "2026-03-02T09:00:00+00:00"
    );
    assert!(b.mails[0].origin.trusted);
    for c in &log {
        assert!(
            ["LOGIN ", "EXAMINE ", "UID SEARCH ", "UID FETCH ", "LOGOUT"]
                .iter()
                .any(|ok| c.starts_with(ok)),
            "{c}"
        );
    }
    let fetch = log.iter().find(|c| c.starts_with("UID FETCH")).unwrap();
    assert!(fetch.contains("BODY.PEEK[HEADER]"), "{fetch}");
    assert!(log.iter().any(|c| c.contains("FROM \"treatwell\"")));

    let (r, _) = run(inbox(&[3, 5, 9]), PASS, at(7, 5)).await;
    let b = r.unwrap();
    assert_eq!((b.mails.len(), b.mails[0].uid, b.cursor), (1, 9, at(7, 9)));
    let (r, _) = run(inbox(&[3, 5]), PASS, at(7, 5)).await;
    assert_eq!(
        (r.as_ref().unwrap().mails.len(), r.unwrap().cursor),
        (0, at(7, 5))
    );
}

#[tokio::test]
async fn si_el_buzon_se_renumera_relee_todo() {
    let (r, _) = run(inbox(&[1, 2]), PASS, at(6, 900)).await;
    let b = r.unwrap();
    assert_eq!((b.mails.len(), b.cursor), (2, at(7, 2)));
}

#[tokio::test]
async fn muchos_correos_se_leen_por_tandas_sin_saltarse_ninguno() {
    let all: Vec<u32> = (1..=250).collect();
    let (r, _) = run(inbox(&all), PASS, NEW).await;
    let b = r.unwrap();
    assert_eq!((b.mails.len(), b.cursor), (200, at(7, 200)));
    let (r, _) = run(inbox(&all), PASS, b.cursor).await;
    let b = r.unwrap();
    assert_eq!((b.mails.len(), b.cursor), (50, at(7, 250)));
}

#[tokio::test]
async fn cada_fallo_se_distingue_y_no_avanza() {
    assert!(matches!(
        run(inbox(&[1]), "mala", NEW).await.0,
        Err(Error::Login)
    ));
    for cut in ["LOGIN", "EXAMINE", "SEARCH", "FETCH"] {
        let mut b = inbox(&[1]);
        b.cut = Some(cut);
        assert!(run(b, PASS, NEW).await.0.is_err(), "{cut}");
    }
    for refuse in ["EXAMINE", "SEARCH", "FETCH"] {
        let mut b = inbox(&[1]);
        b.refuse = Some(refuse);
        assert!(run(b, PASS, NEW).await.0.is_err(), "{refuse}");
    }
    let mut b = inbox(&[1, 2]);
    b.missing = Some(2);
    assert!(matches!(run(b, PASS, NEW).await.0, Err(Error::Protocol)));
}

#[tokio::test]
async fn una_cabecera_gigante_no_se_da_por_buena() {
    let mut b = inbox(&[1]);
    b.mails[0].1 = head(1).trim_end().to_owned() + "\r\nX: " + &"a".repeat(100_000) + "\r\n\r\n";
    let (r, _) = run(b, PASS, NEW).await;
    assert!(!r.unwrap().mails[0].origin.trusted);
}

#[tokio::test]
async fn un_certificado_que_no_vale_corta_antes_de_enviar_nada() {
    use rustls::ServerConfig;
    use rustls::pki_types::PrivateKeyDer;
    let key = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let server = ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![key.cert.der().clone()],
        PrivateKeyDer::Pkcs8(key.signing_key.serialize_der().into()),
    )
    .unwrap();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let t = tokio::spawn(async move {
        let (s, _) = l.accept().await.unwrap();
        tokio_rustls::TlsAcceptor::from(Arc::new(server))
            .accept(s)
            .await
            .is_ok()
    });
    assert!(matches!(
        connect("localhost", port, haeven_mail::tls().unwrap()).await,
        Err(Error::Network)
    ));
    assert!(!t.await.unwrap());
}
