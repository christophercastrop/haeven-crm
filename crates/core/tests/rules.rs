//! Reglas de la barbería contra una base de datos real en una carpeta temporal.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, TimeZone, Utc};
use haeven_core::catalog::{ServiceInput, example_catalog};
use haeven_core::clients::*;
use haeven_core::mailbox::*;
use haeven_core::photos::process_photo;
use haeven_core::visits::*;
use haeven_core::{Actor, Error, Store, backup};
use tempfile::TempDir;

struct Shop {
    dir: TempDir,
    now: Arc<Mutex<DateTime<Utc>>>,
    s: Store,
    owner: Actor,
    ana: Actor,
    leo: Actor,
}

const ALL: Consents = Consents {
    profile: true,
    photos: true,
    contact: true,
};

/// Hash cualquiera: estos tests no verifican PIN y Argon2 es lento a propósito.
fn login(s: &Store, id: i64, hash: &str) -> Actor {
    s.open_session(id, hash).unwrap().1
}

fn shop() -> Shop {
    let dir = TempDir::new().unwrap();
    // Martes 10 de noviembre de 2026, 11:00 en Tortosa.
    let now = Arc::new(Mutex::new(
        Utc.with_ymd_and_hms(2026, 11, 10, 10, 0, 0).unwrap(),
    ));
    let clock = now.clone();
    let mut s =
        Store::open_with_clock(dir.path(), Arc::new(move || *clock.lock().unwrap())).unwrap();
    let o = s.create_first_owner("Dueño", "h0").unwrap();
    let owner = login(&s, o, "h0");
    let a = s.create_barber(&owner, "Ana", "h1").unwrap();
    let l = s.create_barber(&owner, "Leo", "h2").unwrap();
    s.import_services(&owner, &example_catalog()).unwrap();
    let (ana, leo) = (login(&s, a, "h1"), login(&s, l, "h2"));
    Shop {
        dir,
        now,
        s,
        owner,
        ana,
        leo,
    }
}

impl Shop {
    fn pass(&self, d: Duration) {
        *self.now.lock().unwrap() += d;
    }
    fn client(&mut self, name: &str, consents: Consents) -> i64 {
        self.s
            .create_client(&self.owner, &input(name), consents)
            .unwrap()
    }
    fn book(&mut self, client: i64, at: DateTime<Utc>) -> i64 {
        self.s
            .create_appointment(&self.owner, &appt(client, at))
            .unwrap()
    }
    fn at(&self) -> DateTime<Utc> {
        self.s.now()
    }
    fn files(&self) -> usize {
        std::fs::read_dir(self.dir.path().join("photos"))
            .unwrap()
            .count()
    }
}

fn input(name: &str) -> ClientInput {
    let (f, l) = name
        .split_once(' ')
        .map_or((name, None), |(f, l)| (f, Some(l.to_owned())));
    ClientInput {
        first_name: f.into(),
        last_name: l,
        phone: None,
        email: None,
        notes: None,
        known_before: None,
    }
}
fn appt(client_id: i64, at: DateTime<Utc>) -> AppointmentInput {
    AppointmentInput {
        client_id,
        starts_at: at.to_rfc3339(),
        service_id: None,
        barber_id: None,
    }
}
fn visit(req: &str) -> VisitInput {
    VisitInput {
        request_id: format!("peticion-{req}"),
        service_ids: vec![1],
        covered: BTreeMap::new(),
        recipe: BTreeMap::new(),
        payment_method: "treatwell".into(),
        barber_id: None,
        appointment_id: None,
        total_eur: None,
        cut_notes: None,
        next_topic: None,
        traits: BTreeMap::new(),
    }
}
fn traits(k: &str, v: &[&str]) -> Traits {
    BTreeMap::from([(k.to_owned(), v.iter().map(|s| s.to_string()).collect())])
}
fn jpeg() -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbImage::from_pixel(40, 20, image::Rgb([200, 10, 10]))
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Jpeg)
        .unwrap();
    out
}
macro_rules! fails {
    ($e:expr, $p:pat) => {
        match $e {
            Err($p) => {}
            other => panic!(
                "se esperaba {}, llegó {:?}",
                stringify!($p),
                other.map(|_| "Ok")
            ),
        }
    };
}

// ---- Acceso ----

#[test]
fn barbero_sin_relacion_no_ve_ni_toca_la_ficha() {
    let mut t = shop();
    let c = t.client("Marc Prueba", ALL);
    let photo =
        t.s.add_photo(&t.owner, c, None, &process_photo(&jpeg()).unwrap())
            .unwrap();
    let a = t.ana.clone();
    fails!(t.s.client_view(&a, c), Error::NotFound(_));
    fails!(t.s.update_client(&a, c, &input("X")), Error::NotFound(_));
    fails!(
        t.s.update_traits(&a, c, &traits("bebida", &["Agua"])),
        Error::NotFound(_)
    );
    fails!(
        t.s.set_consent(&a, c, ConsentKind::Photos, false),
        Error::NotFound(_)
    );
    fails!(t.s.create_visit(&a, c, &visit("1")), Error::NotFound(_));
    fails!(
        t.s.add_photo(&a, c, None, &process_photo(&jpeg()).unwrap()),
        Error::NotFound(_)
    );
    fails!(t.s.read_photo(&a, photo, true), Error::NotFound(_));
    fails!(t.s.delete_photo(&a, photo), Error::NotFound(_));
    // La vía indirecta: darse acceso creando una cita.
    let now = t.at();
    fails!(
        t.s.create_appointment(&a, &appt(c, now)),
        Error::NotFound(_)
    );
}

#[test]
fn cita_de_hoy_da_acceso_solo_hoy_y_cancelada_no_lo_da() {
    let mut t = shop();
    let c = t.client("Marc Prueba", ALL);
    let now = t.at();
    t.book(c, now + Duration::days(1));
    assert!(t.s.client_view(&t.ana, c).is_err());
    let hoy = t.book(c, now + Duration::hours(2));
    assert!(t.s.client_view(&t.ana, c).is_ok());
    t.s.set_appointment_status(&t.owner, hoy, AppointmentStatus::Cancelled)
        .unwrap();
    assert!(t.s.client_view(&t.ana, c).is_err());
    let a = t.ana.clone();
    fails!(
        t.s.set_appointment_status(&a, hoy, AppointmentStatus::Booked),
        Error::NotFound(_)
    );
}

#[test]
fn ficha_creada_por_el_barbero_caduca_a_las_24_horas_y_no_se_puede_renovar_con_citas_futuras() {
    let mut t = shop();
    let a = t.ana.clone();
    let c = t.s.create_client(&a, &input("Nuevo"), ALL).unwrap();
    assert!(t.s.client_view(&a, c).is_ok());
    assert!(t.s.client_view(&t.leo, c).is_err());
    let now = t.at();
    fails!(
        t.s.create_appointment(&a, &appt(c, now + Duration::days(1))),
        Error::Forbidden(_)
    );
    t.pass(Duration::hours(25));
    assert!(t.s.client_view(&a, c).is_err());
    assert!(t.s.client_view(&t.owner, c).is_ok());
}

#[test]
fn solo_responsable() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let now = t.at();
    t.book(c, now); // Con acceso a la ficha, para que el fallo sea por papel.
    let a = t.ana.clone();
    fails!(t.s.search_clients(&a, ""), Error::OwnerOnly);
    fails!(t.s.export_client(&a, c), Error::OwnerOnly);
    fails!(t.s.delete_client(&a, c), Error::OwnerOnly);
    fails!(t.s.users(&a), Error::OwnerOnly);
    fails!(t.s.create_barber(&a, "Otro", "h"), Error::OwnerOnly);
    fails!(t.s.update_user(&a, a.id, None, Some("h")), Error::OwnerOnly);
    fails!(
        t.s.import_services(&a, &example_catalog()),
        Error::OwnerOnly
    );
    fails!(
        t.s.update_service(
            &a,
            1,
            &ServicePatch {
                price_eur: Some(1.0),
                active: None,
                kind: None
            }
        ),
        Error::OwnerOnly
    );
    fails!(t.s.audit_rows(&a), Error::OwnerOnly);
    fails!(t.s.require_owner(&a), Error::OwnerOnly);
    let mañana = t.s.today().succ_opt().unwrap();
    fails!(t.s.agenda(&a, mañana), Error::Forbidden(_));
    assert_eq!(t.s.agenda(&a, t.s.today()).unwrap().len(), 1);
}

// ---- Usuarios y sesiones ----

#[test]
fn baja_y_cambio_de_pin_cortan_la_sesion() {
    let mut t = shop();
    let (tok, _) = t.s.open_session(t.ana.id, "h1").unwrap();
    assert!(t.s.resolve_session(&tok).is_ok());
    t.s.update_user(&t.owner, t.ana.id, None, Some("nuevo"))
        .unwrap();
    fails!(t.s.resolve_session(&tok), Error::Unauthenticated);
    fails!(t.s.open_session(t.ana.id, "h1"), Error::Unauthenticated);
    let (tok, _) = t.s.open_session(t.ana.id, "nuevo").unwrap();
    t.s.update_user(&t.owner, t.ana.id, Some(false), None)
        .unwrap();
    fails!(t.s.resolve_session(&tok), Error::Unauthenticated);
    fails!(t.s.open_session(t.ana.id, "nuevo"), Error::Unauthenticated);
    assert!(t.s.login_names().unwrap().iter().all(|u| u.name != "Ana"));
}

#[test]
fn la_sesion_caduca() {
    let t = shop();
    let (tok, _) = t.s.open_session(t.owner.id, "h0").unwrap();
    t.pass(Duration::hours(11));
    assert!(t.s.resolve_session(&tok).is_ok());
    t.pass(Duration::hours(2));
    fails!(t.s.resolve_session(&tok), Error::Unauthenticated);
}

#[test]
fn no_se_queda_sin_responsable_ni_se_configura_dos_veces() {
    let mut t = shop();
    let o = t.owner.clone();
    fails!(
        t.s.update_user(&o, o.id, Some(false), None),
        Error::Conflict(_)
    );
    assert!(
        t.s.pin_hash_of(o.id).unwrap().is_some(),
        "la baja rechazada no debe quedar guardada"
    );
    fails!(t.s.create_first_owner("Intruso", "h"), Error::Conflict(_));
}

// ---- Consentimientos ----

#[test]
fn sin_permiso_no_se_guarda_nada_personal() {
    let mut t = shop();
    let c = t.client("Marc", Consents::default());
    let o = t.owner.clone();
    fails!(
        t.s.update_traits(&o, c, &traits("bebida", &["Agua"])),
        Error::Consent(_)
    );
    let mut i = input("Marc");
    i.notes = Some("nota".into());
    fails!(t.s.update_client(&o, c, &i), Error::Consent(_));
    fails!(
        t.s.create_client(&o, &i, Consents::default()),
        Error::Consent(_)
    );
    fails!(
        t.s.add_photo(&o, c, None, &process_photo(&jpeg()).unwrap()),
        Error::Consent(_)
    );
    let mut v = visit("tema");
    v.next_topic = Some("boda".into());
    fails!(t.s.create_visit(&o, c, &v), Error::Consent(_));
    // Las preferencias dentro de la visita deshacen también la visita: nada a medias.
    let mut v = visit("rasgos");
    v.traits = traits("bebida", &["Agua"]);
    fails!(t.s.create_visit(&o, c, &v), Error::Consent(_));
    assert_eq!(t.s.client_view(&o, c).unwrap().visit_count, 0);
    assert_eq!(t.files(), 0);
}

#[test]
fn el_barbero_no_puede_borrar_datos_retirando_permisos() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let now = t.at();
    t.book(c, now);
    t.s.update_traits(&t.owner, c, &traits("bebida", &["Agua"]))
        .unwrap();
    t.s.add_photo(&t.owner, c, None, &process_photo(&jpeg()).unwrap())
        .unwrap();
    let a = t.ana.clone();
    for k in [ConsentKind::Profile, ConsentKind::Photos] {
        assert_eq!(
            t.s.set_consent(&a, c, k, false).unwrap(),
            ConsentOutcome::Requested
        );
    }
    let v = t.s.client_view(&t.owner, c).unwrap();
    assert_eq!(
        (v.traits.len(), v.photos.len(), t.files()),
        (1, 1, 2),
        "no se ha borrado nada"
    );
    assert!(v.client.withdrawals.photos && !v.client.consents.photos);
    // Congelado: ni datos nuevos ni volver a concederlo sin el responsable.
    fails!(
        t.s.update_traits(&a, c, &traits("bebida", &["Té"])),
        Error::Consent(_)
    );
    fails!(
        t.s.add_photo(&a, c, None, &process_photo(&jpeg()).unwrap()),
        Error::Consent(_)
    );
    fails!(
        t.s.set_consent(&a, c, ConsentKind::Photos, true),
        Error::Forbidden(_)
    );
    assert!(t.s.search_clients(&t.owner, "marc").unwrap()[0].pending_withdrawal);
    // El responsable lo ejecuta.
    for k in [ConsentKind::Profile, ConsentKind::Photos] {
        assert_eq!(
            t.s.set_consent(&t.owner, c, k, false).unwrap(),
            ConsentOutcome::Withdrawn
        );
    }
    let v = t.s.client_view(&t.owner, c).unwrap();
    assert_eq!((v.traits.len(), v.photos.len(), t.files()), (0, 0, 0));
    assert!(!v.client.withdrawals.photos);
}

#[test]
fn retirar_la_ficha_borra_notas_y_temas_pero_no_el_corte() {
    let mut t = shop();
    let mut i = input("Marc");
    i.notes = Some("nota".into());
    let c = t.s.create_client(&t.owner, &i, ALL).unwrap();
    let mut v = visit("1");
    v.next_topic = Some("la boda".into());
    v.cut_notes = Some("2 a los lados".into());
    t.s.create_visit(&t.owner, c, &v).unwrap();
    t.s.set_consent(&t.owner, c, ConsentKind::Profile, false)
        .unwrap();
    let v = t.s.client_view(&t.owner, c).unwrap();
    assert_eq!(v.client.notes, None);
    assert_eq!(v.visits[0].next_topic, None);
    assert_eq!(v.visits[0].cut_notes.as_deref(), Some("2 a los lados"));
}

#[test]
fn borrar_cliente_borra_filas_y_archivos_y_deja_rastro_sin_nombre() {
    let mut t = shop();
    let c = t.client("Nombreunico", ALL);
    let v = t.s.create_visit(&t.owner, c, &visit("1")).unwrap();
    t.s.add_photo(&t.owner, c, Some(v), &process_photo(&jpeg()).unwrap())
        .unwrap();
    assert_eq!(t.files(), 2);
    t.s.delete_client(&t.owner, c).unwrap();
    assert_eq!(t.files(), 0);
    fails!(t.s.client_view(&t.owner, c), Error::NotFound(_));
    assert!(
        t.s.audit_rows(&t.owner)
            .unwrap()
            .iter()
            .any(|r| r.action == "client_delete" && r.entity_id == Some(c))
    );
    // Tampoco quedan restos en el archivo de la base de datos.
    let copy = t.dir.path().join("x.db");
    rusqlite::Connection::open(t.dir.path().join("haeven.db"))
        .unwrap()
        .execute("VACUUM INTO ?", [copy.to_str().unwrap()])
        .unwrap();
    let bytes = std::fs::read(copy).unwrap();
    assert!(
        !bytes
            .windows(11)
            .any(|w| w == b"Nombreunico" || w == b"nombreunico")
    );
}

#[test]
fn las_fotos_sueltas_se_recogen_al_arrancar() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    t.s.add_photo(&t.owner, c, None, &process_photo(&jpeg()).unwrap())
        .unwrap();
    std::fs::write(
        t.dir
            .path()
            .join("photos")
            .join(format!("{}.jpg", "a".repeat(32))),
        b"x",
    )
    .unwrap();
    assert_eq!(t.files(), 3);
    drop(Store::open(t.dir.path()).unwrap());
    assert_eq!(t.files(), 2);
}

// ---- Preferencias ----

#[test]
fn preferencias_validadas() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let o = t.owner.clone();
    for (k, v) in [
        ("alergias", vec!["Látex"]),
        ("perfume", vec!["Inventado"]),
        ("bebida", vec!["Agua", "Té"]),
    ] {
        fails!(t.s.update_traits(&o, c, &traits(k, &v)), Error::Invalid(_));
    }
    let largo = "x".repeat(61);
    fails!(
        t.s.update_traits(&o, c, &traits("aficiones", &[&largo])),
        Error::Invalid(_)
    );
    let saved =
        t.s.update_traits(
            &o,
            c,
            &traits("aficiones", &["Pesca", " Pesca ", "Petanca", ""]),
        )
        .unwrap();
    assert_eq!(saved["aficiones"], ["Pesca", "Petanca"]);
    t.s.update_traits(&o, c, &traits("bebida", &["Agua"]))
        .unwrap();
    let saved = t.s.update_traits(&o, c, &traits("aficiones", &[])).unwrap();
    assert_eq!(
        saved.keys().collect::<Vec<_>>(),
        ["bebida"],
        "vaciar una no toca las demás"
    );
}

// ---- Visitas ----

#[test]
fn visita_completa_cierra_la_cita_y_alimenta_el_resumen() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let now = t.at();
    let ap = t.book(c, now);
    let mañana = t.book(c, now + Duration::days(1));
    assert_eq!(
        t.s.client_view(&t.ana, c)
            .unwrap()
            .open_appointment
            .map(|a| a.id),
        Some(ap)
    );
    let mut v = visit("1");
    v.appointment_id = Some(ap);
    v.service_ids = vec![2, 4, 4];
    v.next_topic = Some("el viaje".into());
    v.traits = traits("bebida", &["Cortado"]);
    t.s.create_visit(&t.ana, c, &v).unwrap();
    assert_eq!(t.s.agenda(&t.owner, t.s.today()).unwrap()[0].status, "done");
    assert!(
        t.s.client_view(&t.ana, c)
            .unwrap()
            .open_appointment
            .is_none(),
        "la de mañana ({mañana}) no cuenta"
    );
    let mut otra = visit("2");
    otra.appointment_id = Some(ap);
    fails!(t.s.create_visit(&t.ana, c, &otra), Error::Conflict(_));
    t.pass(Duration::days(30));
    t.s.create_visit(&t.owner, c, &visit("3")).unwrap();
    t.pass(Duration::days(10));
    let r = t.s.client_view(&t.owner, c).unwrap();
    assert_eq!(
        (r.visit_count, r.days_since_last_visit, r.avg_interval_days),
        (2, Some(10), Some(30))
    );
    assert_eq!(r.visits[1].total_cents, Some(3800));
    assert_eq!(r.visits[1].services.len(), 2);
    assert_eq!(r.traits["bebida"], ["Cortado"]);
}

#[test]
fn reintentar_el_guardado_no_duplica() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let d = t.client("Otro", ALL);
    let id = t.s.create_visit(&t.owner, c, &visit("1")).unwrap();
    assert_eq!(t.s.create_visit(&t.owner, c, &visit("1")).unwrap(), id);
    assert_eq!(t.s.client_view(&t.owner, c).unwrap().visit_count, 1);
    fails!(
        t.s.create_visit(&t.owner, d, &visit("1")),
        Error::Conflict(_)
    );
}

#[test]
fn el_barbero_firma_sus_visitas_y_no_ve_importes_ajenos() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let now = t.at();
    t.book(c, now);
    let mut v = visit("1");
    v.barber_id = Some(t.leo.id);
    t.s.create_visit(&t.ana, c, &v).unwrap();
    t.s.create_visit(&t.owner, c, &visit("2")).unwrap();
    let seen = t.s.client_view(&t.ana, c).unwrap().visits;
    let (mine, other) = (&seen[1], &seen[0]);
    assert_eq!(
        (mine.barber_name.as_str(), mine.total_cents),
        ("Ana", Some(2000))
    );
    assert_eq!(
        (
            other.total_cents,
            &other.payment_method,
            other.services[0].price_cents
        ),
        (None, &None, None)
    );
}

#[test]
fn visita_con_datos_incorrectos() {
    let mut t = shop();
    let (c, d) = (t.client("Marc", ALL), t.client("Otro", ALL));
    let now = t.at();
    let de_otro = t.book(d, now);
    let de_mañana = t.book(c, now + Duration::days(1));
    let o = t.owner.clone();
    let mut go = |f: &dyn Fn(&mut VisitInput)| {
        let mut v = visit("mal");
        f(&mut v);
        t.s.create_visit(&o, c, &v)
    };
    fails!(go(&|v| v.service_ids = vec![]), Error::Invalid(_));
    fails!(go(&|v| v.service_ids = vec![999]), Error::Invalid(_));
    fails!(
        go(&|v| v.payment_method = "trueque".into()),
        Error::Invalid(_)
    );
    fails!(go(&|v| v.total_eur = Some(-1.0)), Error::Invalid(_));
    fails!(go(&|v| v.total_eur = Some(f64::NAN)), Error::Invalid(_));
    fails!(go(&|v| v.barber_id = Some(99)), Error::Invalid(_));
    fails!(go(&|v| v.appointment_id = Some(de_otro)), Error::Invalid(_));
    fails!(
        go(&|v| v.appointment_id = Some(de_mañana)),
        Error::Invalid(_)
    );
    fails!(go(&|v| v.appointment_id = Some(99)), Error::NotFound(_));
    assert!(go(&|v| v.total_eur = Some(0.0)).is_ok());
}

#[test]
fn cambiar_la_tarifa_no_altera_el_historial() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    t.s.create_visit(&t.owner, c, &visit("1")).unwrap();
    t.s.update_service(
        &t.owner,
        1,
        &ServicePatch {
            price_eur: Some(99.0),
            active: Some(false),
            kind: None,
        },
    )
    .unwrap();
    let v = &t.s.client_view(&t.owner, c).unwrap().visits[0];
    assert_eq!(
        (v.total_cents, v.services[0].price_cents),
        (Some(2000), Some(2000))
    );
    fails!(
        t.s.create_visit(&t.owner, c, &visit("2")),
        Error::Invalid(_)
    );
}

#[test]
fn el_responsable_cierra_tarde_con_la_fecha_real() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let at = t.at();
    let ap = t.book(c, at);
    t.pass(Duration::days(3));
    let mut v = visit("1");
    v.appointment_id = Some(ap);
    t.s.create_visit(&t.owner, c, &v).unwrap();
    assert_eq!(
        t.s.client_view(&t.owner, c).unwrap().days_since_last_visit,
        Some(3)
    );
}

#[test]
fn catalogo_se_actualiza_sin_duplicar_y_rechaza_todo_si_algo_falla() {
    let mut t = shop();
    let n = t.s.services(true).unwrap().len();
    let mut list = example_catalog();
    list[0].price_eur = 25.0;
    t.s.import_services(&t.owner, &list).unwrap();
    let all = t.s.services(true).unwrap();
    assert_eq!((all.len(), all[0].price_cents), (n, 2500));
    list[0].price_eur = 50.0;
    list.push(ServiceInput {
        category: "X".into(),
        name: "Mal".into(),
        duration_min: None,
        price_eur: -5.0,
        sessions: 1,
        kind: None,
    });
    fails!(t.s.import_services(&t.owner, &list), Error::Invalid(_));
    assert_eq!(t.s.services(true).unwrap()[0].price_cents, 2500);
}

// ---- Búsqueda y fechas ----

#[test]
fn busqueda_sin_tildes_y_sin_comodines() {
    let mut t = shop();
    let mut i = input("José Muñoz");
    i.phone = Some("+34 600 11 22 33".into());
    t.s.create_client(&t.owner, &i, ALL).unwrap();
    t.client("Marc", ALL);
    let n = |q: &str| t.s.search_clients(&t.owner, q).unwrap().len();
    assert_eq!(
        (
            n("jose munoz"),
            n("MUÑOZ"),
            n("600112233"),
            n("600 11"),
            n("")
        ),
        (1, 1, 1, 1, 2)
    );
    assert_eq!((n("%"), n("_")), (0, 0));
}

#[test]
fn dias_de_cambio_de_hora() {
    let t = shop();
    // 25 de octubre de 2026: el día dura 25 horas. 23:30 local = 22:30 UTC sigue siendo ese día.
    *t.now.lock().unwrap() = Utc.with_ymd_and_hms(2026, 10, 25, 22, 30, 0).unwrap();
    assert_eq!(t.s.today().to_string(), "2026-10-25");
    let mut t = t;
    let c = t.client("Marc", ALL);
    for h in [
        "2026-10-24T21:59:00Z",
        "2026-10-24T22:00:00Z",
        "2026-10-25T22:59:00Z",
        "2026-10-25T23:00:00Z",
    ] {
        t.book(c, h.parse().unwrap());
    }
    let day = |d: &str| t.s.agenda(&t.owner, d.parse().unwrap()).unwrap().len();
    assert_eq!(
        (day("2026-10-24"), day("2026-10-25"), day("2026-10-26")),
        (1, 2, 1)
    );
}

#[test]
fn se_niega_a_abrir_datos_de_una_version_mas_nueva() {
    let t = shop();
    let path = t.dir.path().to_owned();
    rusqlite::Connection::open(path.join("haeven.db"))
        .unwrap()
        .pragma_update(None, "user_version", 99)
        .unwrap();
    assert!(Store::open(&path).is_err());
}

// ---- Fotos ----

#[test]
fn la_foto_se_reescribe_sin_metadatos_y_orientada() {
    // JPEG con EXIF: orientación 6 (girar 90°) y un texto que hace de dato privado.
    let mut tiff = b"MM\0\x2a\0\0\0\x08\0\x02".to_vec();
    tiff.extend(b"\x01\x12\0\x03\0\0\0\x01\0\x06\0\0"); // Orientation = 6
    tiff.extend(b"\x01\x0e\0\x02\0\0\0\x0b\0\0\0\x26"); // ImageDescription en offset 38
    tiff.extend(b"\0\0\0\0GPS-SECRETO");
    let mut exif = b"Exif\0\0".to_vec();
    exif.extend(tiff);
    let plain = jpeg();
    let mut img = plain[..2].to_vec();
    img.extend([0xff, 0xe1]);
    img.extend(((exif.len() + 2) as u16).to_be_bytes());
    img.extend(&exif);
    img.extend(&plain[2..]);

    let mut t = shop();
    let c = t.client("Marc", ALL);
    let id =
        t.s.add_photo(&t.owner, c, None, &process_photo(&img).unwrap())
            .unwrap();
    for thumb in [false, true] {
        let out = t.s.read_photo(&t.owner, id, thumb).unwrap();
        assert!(
            !out.windows(4).any(|w| w == b"Exif") && !out.windows(11).any(|w| w == b"GPS-SECRETO")
        );
        let o = image::load_from_memory(&out).unwrap();
        assert_eq!((o.width(), o.height()), (20, 40), "debe quedar girada");
    }
}

#[test]
fn se_rechaza_lo_que_no_es_una_foto() {
    for b in [&b"<svg onload=alert(1)>"[..], b"", b"\xff\xd8\xff\xe0roto"] {
        fails!(process_photo(b), Error::Invalid(_));
    }
}

#[test]
fn el_barbero_solo_borra_sus_fotos_recientes() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let now = t.at();
    t.book(c, now);
    let p = process_photo(&jpeg()).unwrap();
    let ajena = t.s.add_photo(&t.owner, c, None, &p).unwrap();
    let mia = t.s.add_photo(&t.ana, c, None, &p).unwrap();
    let a = t.ana.clone();
    fails!(t.s.delete_photo(&a, ajena), Error::Forbidden(_));
    t.s.delete_photo(&a, mia).unwrap();
    assert_eq!(t.files(), 2);
}

// ---- Copias ----

fn backup_of(t: &Shop, phrase: &str) -> std::path::PathBuf {
    t.s.snapshot()
        .unwrap()
        .write(&t.dir.path().join("copias"), phrase)
        .unwrap()
}
fn no_leftovers(dir: &Path) {
    for e in std::fs::read_dir(dir).unwrap() {
        let n = e.unwrap().file_name().into_string().unwrap();
        assert!(
            !n.starts_with("copia-") && !n.starts_with("prueba-") && !n.ends_with(".parcial"),
            "resto sin borrar: {n}"
        );
    }
}

#[test]
fn copia_cifrada_se_restaura_entera() {
    let mut t = shop();
    let c = t.client("Nombreunico", ALL);
    t.s.create_visit(&t.owner, c, &visit("1")).unwrap();
    t.s.add_photo(&t.owner, c, None, &process_photo(&jpeg()).unwrap())
        .unwrap();
    // Más de un bloque de 1 MiB, con datos que no se comprimen.
    let big: Vec<u8> = (0..3_000_000).map(|_| rand::random()).collect();
    std::fs::write(t.dir.path().join("photos/grande.bin"), &big).unwrap();
    let phrase = backup::generate_passphrase();
    let file = backup_of(&t, &phrase);
    let raw = std::fs::read(&file).unwrap();
    assert!(raw.len() > 2 * 1024 * 1024);
    assert!(!raw.windows(11).any(|w| w == b"Nombreunico"));

    let target = t.dir.path().join("restaurada");
    let r = backup::restore(&file, &format!(" {} \n", phrase.to_uppercase()), &target).unwrap();
    assert_eq!(
        (r.clients, r.visits, r.photos, r.missing_photos),
        (1, 1, 1, 0)
    );
    assert_eq!(
        std::fs::read(target.join("photos/grande.bin")).unwrap(),
        big
    );
    let s = Store::open(&target).unwrap();
    assert_eq!(
        s.client_view(&t.owner, c).unwrap().client.first_name,
        "Nombreunico"
    );
    fails!(backup::restore(&file, &phrase, &target), Error::Conflict(_));
    no_leftovers(t.dir.path());
    no_leftovers(&t.dir.path().join("copias"));
}

#[test]
fn copia_manipulada_o_frase_incorrecta_se_rechazan() {
    let t = shop();
    std::fs::write(
        t.dir.path().join("photos/x.bin"),
        (0..2_500_000).map(|_| rand::random()).collect::<Vec<u8>>(),
    )
    .unwrap();
    let file = backup_of(&t, "frase-buena");
    let good = std::fs::read(&file).unwrap();
    let bad = t.dir.path().join("mala.hvbk");
    let block = 1024 * 1024 + 16;
    let mut flipped = good.clone();
    flipped[block + 100] ^= 1;
    let truncated = good[..28 + block].to_vec(); // Corte justo entre bloques.
    let mut swapped = good[..28].to_vec();
    swapped.extend(&good[28 + block..28 + 2 * block]);
    swapped.extend(&good[28..28 + block]);
    swapped.extend(&good[28 + 2 * block..]);
    for (name, data) in [
        ("bit", flipped),
        ("cortada", truncated),
        ("reordenada", swapped),
        ("vacía", vec![]),
    ] {
        std::fs::write(&bad, data).unwrap();
        assert!(
            backup::check_backup(&bad, "frase-buena", t.dir.path()).is_err(),
            "{name}"
        );
    }
    fails!(
        backup::check_backup(&file, "otra", t.dir.path()),
        Error::Invalid(_)
    );
    assert!(backup::check_backup(&file, "frase-buena", t.dir.path()).is_ok());
    no_leftovers(t.dir.path());
}

#[test]
fn se_conservan_30_copias() {
    let t = shop();
    let dir = t.dir.path().join("copias");
    std::fs::create_dir(&dir).unwrap();
    for i in 0..35 {
        std::fs::write(dir.join(format!("haeven-20260101-0000{i:02}.hvbk")), b"").unwrap();
    }
    std::fs::write(dir.join("apuntes.txt"), b"ajeno").unwrap();
    let new = backup_of(&t, "f");
    let left = backup::list_backups(&dir).unwrap();
    assert_eq!((left.len(), left.last()), (30, Some(&new)));
    assert!(dir.join("apuntes.txt").exists());
}

// ---- Fase 2b ----

#[test]
fn lo_incluido_en_plan_o_bono_no_suma() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    // Corte del plan (20 €) + barba pagada (12 €).
    let mut v = visit("1");
    v.service_ids = vec![1, 3];
    v.covered = BTreeMap::from([(1, Covered::Subscription)]);
    v.payment_method = "card".into();
    t.s.create_visit(&t.owner, c, &v).unwrap();
    // Todo incluido: 0 € y sin método, diga lo que diga quien llama.
    let mut v = visit("2");
    v.covered = BTreeMap::from([(1, Covered::Voucher)]);
    t.s.create_visit(&t.owner, c, &v).unwrap();
    let r = t.s.client_view(&t.owner, c).unwrap().visits;
    assert_eq!(
        (r[1].total_cents, r[1].payment_method.as_deref()),
        (Some(1200), Some("card"))
    );
    assert_eq!(
        (
            r[0].total_cents,
            r[0].payment_method.as_deref(),
            r[0].services[0].price_cents
        ),
        (Some(0), Some("included"), Some(2000))
    );
    // Comprar el bono no es gastar una sesión; ni se incluye lo que no se ha hecho; ni se elude decir cómo pagó.
    let mut v = visit("3");
    v.service_ids = vec![6];
    v.covered = BTreeMap::from([(6, Covered::Voucher)]);
    fails!(t.s.create_visit(&t.owner, c, &v), Error::Invalid(_));
    v.service_ids = vec![1];
    fails!(t.s.create_visit(&t.owner, c, &v), Error::Invalid(_));
    for m in ["included", "subscription", "voucher"] {
        let mut v = visit("4");
        v.payment_method = m.into();
        fails!(t.s.create_visit(&t.owner, c, &v), Error::Invalid(_));
    }
}

#[test]
fn un_barbero_no_puede_renovarse_el_acceso_ni_con_ayuda() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let now = t.at();
    let ap = t.book(c, now);
    let mut v = visit("0");
    v.appointment_id = Some(ap);
    let (ana, leo) = (t.ana.clone(), t.leo.clone());
    t.s.create_visit(&ana, c, &v).unwrap();
    t.pass(Duration::hours(20)); // Ya es otro día: queda la ventana de 24 h de Ana.
    assert!(t.s.client_view(&ana, c).is_ok());
    assert!(t.s.client_view(&leo, c).is_err());
    let now = t.at();
    let propia = t.s.create_appointment(&ana, &appt(c, now)).unwrap();
    assert!(
        t.s.client_view(&leo, c).is_err(),
        "la cita de un barbero no abre la ficha a otro"
    );
    let seen = t.s.agenda(&leo, t.s.today()).unwrap();
    assert!(seen[0].locked);
    let mut v = visit("1");
    v.appointment_id = Some(propia);
    let visita = t.s.create_visit(&ana, c, &v).unwrap();
    t.s.create_visit(&ana, c, &visit("2")).unwrap();
    t.s.update_visit(&ana, visita, &visit("")).unwrap();
    t.pass(Duration::hours(5));
    fails!(t.s.client_view(&ana, c), Error::NotFound(_));
    fails!(
        t.s.update_visit(&ana, visita, &visit("")),
        Error::NotFound(_)
    );
}

#[test]
fn quien_puede_corregir_una_visita() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let now = t.at();
    t.book(c, now);
    let (ana, leo, o) = (t.ana.clone(), t.leo.clone(), t.owner.clone());
    let id = t.s.create_visit(&ana, c, &visit("1")).unwrap();
    fails!(t.s.update_visit(&leo, id, &visit("")), Error::Forbidden(_));
    fails!(t.s.delete_visit(&ana, id), Error::OwnerOnly);
    let mut v = visit("");
    v.cut_notes = Some("corregida".into());
    v.barber_id = Some(leo.id);
    t.s.update_visit(&ana, id, &v).unwrap();
    let r = &t.s.client_view(&ana, c).unwrap().visits[0];
    assert_eq!(
        (r.cut_notes.as_deref(), r.barber_id, r.edited, r.can_edit),
        (Some("corregida"), ana.id, true, true)
    );
    // Importe: solo el responsable, al crear y al corregir.
    v.total_eur = Some(1.0);
    fails!(t.s.update_visit(&ana, id, &v), Error::Forbidden(_));
    fails!(
        t.s.create_visit(
            &ana,
            c,
            &VisitInput {
                request_id: "peticion-x".into(),
                total_eur: Some(1.0),
                ..visit("x")
            }
        ),
        Error::Forbidden(_)
    );
    // Tras corregirla el responsable, el barbero ya no la toca.
    t.s.update_visit(&o, id, &v).unwrap();
    assert_eq!(t.s.client_view(&o, c).unwrap().visits[0].barber_id, leo.id);
    fails!(t.s.update_visit(&ana, id, &visit("")), Error::Forbidden(_));
    v.appointment_id = Some(1);
    fails!(t.s.update_visit(&o, id, &v), Error::Invalid(_));
}

#[test]
fn corregir_conserva_el_precio_antiguo() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let o = t.owner.clone();
    let id = t.s.create_visit(&o, c, &visit("1")).unwrap();
    for (s, off) in [(1, true), (3, false)] {
        t.s.update_service(
            &o,
            s,
            &ServicePatch {
                price_eur: Some(50.0),
                active: off.then_some(false),
                kind: None,
            },
        )
        .unwrap();
    }
    let mut v = visit("");
    v.service_ids = vec![1, 3]; // El 1 ya no se ofrece, pero la visita lo tenía.
    t.s.update_visit(&o, id, &v).unwrap();
    assert_eq!(
        t.s.client_view(&o, c).unwrap().visits[0].total_cents,
        Some(2000 + 5000)
    );
}

#[test]
fn anular_reabre_la_cita_y_conserva_las_fotos() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let (now, o) = (t.at(), t.owner.clone());
    let mut v = visit("1");
    v.appointment_id = Some(t.book(c, now));
    let id = t.s.create_visit(&o, c, &v).unwrap();
    t.s.add_photo(&o, c, Some(id), &process_photo(&jpeg()).unwrap())
        .unwrap();
    t.s.delete_visit(&o, id).unwrap();
    let r = t.s.client_view(&o, c).unwrap();
    assert_eq!(
        (
            r.visit_count,
            r.photos.len(),
            r.photos[0].visit_id,
            t.files()
        ),
        (0, 1, None, 2)
    );
    assert_eq!(
        r.open_appointment.map(|a| Some(a.id)),
        Some(v.appointment_id)
    );
    fails!(t.s.delete_visit(&o, id), Error::NotFound(_));
}

#[test]
fn otro_servicio_no_tapa_el_ultimo_corte_y_la_receta_se_valida() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let o = t.owner.clone();
    let mut v = visit("1");
    v.recipe = BTreeMap::from([
        ("lados".into(), "1,5".into()),
        ("degradado".into(), "Medio".into()),
    ]);
    let corte = t.s.create_visit(&o, c, &v).unwrap();
    t.pass(Duration::days(7));
    let mut masaje = visit("2");
    masaje.service_ids = vec![4];
    t.s.create_visit(&o, c, &masaje).unwrap();
    let r = t.s.client_view(&o, c).unwrap();
    let last = r.last_cut.unwrap();
    assert_eq!(
        (
            last.id,
            last.recipe["lados"].as_str(),
            r.days_since_last_visit
        ),
        (corte, "1,5", Some(0))
    );
    for (k, x) in [("lados", "17"), ("salud", "x")] {
        let mut v = visit("3");
        v.recipe = BTreeMap::from([(k.into(), x.into())]);
        fails!(t.s.create_visit(&o, c, &v), Error::Invalid(_));
    }
}

#[test]
fn tema_hablado_deja_de_salir_y_uno_nuevo_vuelve() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let o = t.owner.clone();
    let mut v = visit("1");
    v.next_topic = Some("el viaje".into());
    let id = t.s.create_visit(&o, c, &v).unwrap();
    let topic = |t: &Shop| t.s.client_view(&t.owner, c).unwrap().pending_topic;
    assert_eq!(topic(&t).as_deref(), Some("el viaje"));
    t.s.finish_topics(&o, c).unwrap();
    assert_eq!(topic(&t), None);
    v.cut_notes = Some("otra cosa".into());
    t.s.update_visit(&o, id, &v).unwrap();
    assert_eq!(topic(&t), None, "corregir las notas no lo resucita");
    v.next_topic = Some("la boda".into());
    t.s.update_visit(&o, id, &v).unwrap();
    assert_eq!(topic(&t).as_deref(), Some("la boda"));
}

#[test]
fn un_habitual_no_sale_como_primera_vez() {
    let mut t = shop();
    let mut i = input("Marc");
    i.known_before = Some(true);
    let c = t.s.create_client(&t.owner, &i, ALL).unwrap();
    let d = t.client("Nuevo", ALL);
    let now = t.at();
    t.book(c, now);
    t.book(d, now);
    t.s.update_client(&t.owner, c, &input("Marc")).unwrap(); // Sin indicarlo, no cambia.
    let l = t.s.agenda(&t.owner, t.s.today()).unwrap();
    assert_eq!((l[0].is_new, l[1].is_new), (false, true));
}

/// Datos como los dejaba la versión 1.
fn v1(dir: &Path) -> rusqlite::Connection {
    std::fs::create_dir_all(dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("haeven.db")).unwrap();
    db.execute_batch(include_str!("../src/schema.sql")).unwrap();
    db.execute_batch(
        "PRAGMA user_version = 1;
         INSERT INTO users VALUES (1,'Dueño','owner','h',1,'2026-01-01T00:00:00.000Z');
         INSERT INTO services VALUES (1,'B','Corte',30,2000,1,1);
         INSERT INTO clients (id,first_name,search_name,created_at,updated_at) VALUES (1,'Marc','marc','2026-01-01T00:00:00.000Z','2026-01-01T00:00:00.000Z');
         INSERT INTO visits VALUES (1,'peticion-a',1,1,NULL,'2026-01-02T10:00:00.000Z','card',2000,'nota',NULL,1,'2026-01-02T10:00:00.000Z');
         INSERT INTO visits VALUES (2,'peticion-b',1,1,NULL,'2026-01-03T10:00:00.000Z','voucher',2000,NULL,NULL,1,'2026-01-03T10:00:00.000Z');
         INSERT INTO visit_services VALUES (1,1,2000),(2,1,2000);",
    )
    .unwrap();
    db
}

#[test]
fn actualizar_desde_la_version_1_conserva_todo_y_deja_copia() {
    let dir = TempDir::new().unwrap();
    drop(v1(dir.path()));
    let s = Store::open(dir.path()).unwrap();
    let o = login(&s, 1, "h");
    let v = s.client_view(&o, 1).unwrap().visits;
    assert_eq!(
        (v[1].total_cents, v[1].cut_notes.as_deref()),
        (Some(2000), Some("nota"))
    );
    assert_eq!(
        (v[0].total_cents, v[0].services[0].covered_by.as_deref()),
        (Some(0), Some("voucher"))
    );
    let copy = rusqlite::Connection::open(dir.path().join("antes-de-actualizar-v1.db")).unwrap();
    let n: (i64, i64) = copy
        .query_row("SELECT count(*), sum(total_cents) FROM visits", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(n, (2, 4000));
}

#[test]
fn una_actualizacion_que_falla_a_mitad_no_toca_los_datos() {
    let dir = TempDir::new().unwrap();
    let db = v1(dir.path());
    // La última instrucción de la segunda migración chocará con esta columna, cuando las demás ya se han ejecutado.
    db.execute_batch("ALTER TABLE clients ADD COLUMN known_before INTEGER")
        .unwrap();
    drop(db);
    assert!(Store::open(dir.path()).is_err());
    let db = rusqlite::Connection::open(dir.path().join("haeven.db")).unwrap();
    let v: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    let total: i64 = db
        .query_row("SELECT sum(total_cents) FROM visits", [], |r| r.get(0))
        .unwrap();
    assert_eq!((v, total), (1, 4000));
    assert!(
        db.prepare("SELECT kind FROM services").is_err(),
        "no debe quedar a medias"
    );
}

/// Cada regla por separado, con acceso a la ficha concedido por el responsable: así ninguna tapa a otra.
#[test]
fn cada_limite_de_correccion_actua_solo() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let now = t.at();
    t.book(c, now);
    let (ana, o) = (t.ana.clone(), t.owner.clone());
    // La registró el responsable a nombre de Ana.
    let mut v = visit("1");
    v.barber_id = Some(ana.id);
    let ajena = t.s.create_visit(&o, c, &v).unwrap();
    fails!(
        t.s.update_visit(&ana, ajena, &visit("")),
        Error::Forbidden(_)
    );
    // La registró Ana y el responsable la corrigió sin cambiar de barbero.
    let revisada = t.s.create_visit(&ana, c, &visit("2")).unwrap();
    t.s.update_visit(&o, revisada, &visit("")).unwrap();
    fails!(
        t.s.update_visit(&ana, revisada, &visit("")),
        Error::Forbidden(_)
    );
    // Más de 24 h después, aunque hoy tenga cita con ese cliente.
    let vieja = t.s.create_visit(&ana, c, &visit("3")).unwrap();
    t.pass(Duration::hours(25));
    let now = t.at();
    t.book(c, now);
    assert!(
        t.s.client_view(&ana, c)
            .unwrap()
            .visits
            .iter()
            .all(|v| !v.can_edit)
    );
    fails!(
        t.s.update_visit(&ana, vieja, &visit("")),
        Error::Forbidden(_)
    );
}

#[test]
fn aviso_solo_de_citas_pendientes_que_empiezan_pronto() {
    let mut t = shop();
    let c = t.client("Marc", ALL);
    let now = t.at();
    let m = Duration::minutes;
    t.book(c, now - m(5));
    let ya = t.book(c, now + m(9));
    t.book(c, now + m(11));
    let cancelada = t.book(c, now + m(8));
    let o = t.owner.clone();
    t.s.set_appointment_status(&o, cancelada, AppointmentStatus::Cancelled)
        .unwrap();
    let l = t.s.starting_soon(10).unwrap();
    assert_eq!(
        (l.len(), l[0].id, l[0].name.as_str(), l[0].time.len()),
        (1, ya, "Marc", 5)
    );
    t.pass(Duration::hours(3));
    assert!(
        t.s.starting_soon(10).unwrap().is_empty(),
        "un PC que despierta tarde no avisa de lo pasado"
    );
}

#[test]
fn recuperar_exige_app_vacia_y_no_hereda_lo_del_pc_antiguo() {
    let mut t = shop();
    t.s.set_setting("backup_dir", "/no/existe/usb").unwrap();
    t.s.set_setting("lan", "1").unwrap();
    t.s.connect_mailbox(&t.owner, "a@gmail.com").unwrap();
    let file = backup_of(&t, "frase");

    // Con usuarios no se pisa nada, aunque la ruta HTTP dejara pasar la petición.
    let mut busy = shop();
    fails!(
        busy.s.recover(&file, "frase", || Ok(())),
        Error::Conflict(_)
    );

    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::open(dir.path()).unwrap();
    // Si no se puede guardar la frase, no se cambia nada.
    assert!(
        s.recover(&file, "frase", || Err(Error::invalid("x")))
            .is_err()
    );
    assert!(s.needs_setup().unwrap());
    s.recover(&file, "frase", || Ok(())).unwrap();
    assert!(!s.needs_setup().unwrap());
    assert_eq!(s.setting("backup_dir").unwrap(), None);
    assert_eq!(s.setting("lan").unwrap(), None);
    assert_eq!(s.mail_position().unwrap(), None);
    no_leftovers(dir.path());
}

#[test]
fn una_copia_sin_usuarios_no_se_recupera() {
    let old = tempfile::tempdir().unwrap();
    let copies = old.path().join("copias");
    let file = Store::open(old.path())
        .unwrap()
        .snapshot()
        .unwrap()
        .write(&copies, "frase")
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::open(dir.path()).unwrap();
    fails!(s.recover(&file, "frase", || Ok(())), Error::Invalid(_));
}

fn mail(id: &str, at: DateTime<Utc>, trusted: bool) -> SeenMail {
    SeenMail {
        message_id: id.into(),
        uid: 1,
        received_at: at,
        trusted,
        signer: "treatwell.es".into(),
    }
}
fn to(address: &str, last_uid: u32) -> MailPosition {
    MailPosition {
        address: address.into(),
        validity: 1,
        last_uid,
    }
}

#[test]
fn el_mismo_correo_cuenta_una_vez_y_lo_viejo_se_borra() {
    let mut t = shop();
    let (now, o) = (t.at(), t.owner.clone());
    t.s.connect_mailbox(&o, "a@gmail.com").unwrap();
    let l = [
        mail("<1>", now, true),
        mail("<1>", now, true),
        mail("<2>", now, false),
    ];
    for _ in 0..2 {
        t.s.record_mail(&to("a@gmail.com", 9), &l).unwrap();
    }
    let m = t.s.mail_status(&o).unwrap().unwrap();
    assert_eq!((m.received, m.rejected), (1, 1));
    assert_eq!(t.s.mail_position().unwrap(), Some(to("a@gmail.com", 9)));
    t.pass(Duration::days(41));
    t.s.record_mail(&to("a@gmail.com", 9), &[]).unwrap();
    assert_eq!(
        t.s.mail_status(&owner_again(&t)).unwrap().unwrap().received,
        0
    );
}

/// La sesión caduca al pasar días: vuelve a entrar.
fn owner_again(t: &Shop) -> Actor {
    login(&t.s, t.owner.id, "h0")
}

#[test]
fn una_lectura_que_acaba_tras_desconectar_no_escribe_nada() {
    let mut t = shop();
    let (now, o) = (t.at(), t.owner.clone());
    t.s.connect_mailbox(&o, "a@gmail.com").unwrap();
    t.s.connect_mailbox(&o, "b@gmail.com").unwrap();
    t.s.record_mail(&to("a@gmail.com", 50), &[mail("<1>", now, true)])
        .unwrap();
    t.s.record_mail_error("a@gmail.com", "x").unwrap();
    let m = t.s.mail_status(&o).unwrap().unwrap();
    assert_eq!((m.received, m.error), (0, None));
    assert_eq!(t.s.mail_position().unwrap().unwrap().last_uid, 0);
    t.s.disconnect_mailbox(&o).unwrap();
    t.s.record_mail(&to("b@gmail.com", 50), &[mail("<1>", now, true)])
        .unwrap();
    assert!(t.s.mail_position().unwrap().is_none());
}

#[test]
fn aviso_en_la_agenda_si_el_correo_falla_o_calla() {
    let mut t = shop();
    let o = t.owner.clone();
    let m = Duration::minutes;
    assert_eq!(
        t.s.mail_warning(&o).unwrap(),
        None,
        "sin conectar no molesta"
    );
    t.s.connect_mailbox(&o, "a@gmail.com").unwrap();
    t.s.record_mail_error("a@gmail.com", "Sin internet.")
        .unwrap();
    t.pass(m(29));
    t.s.record_mail_error("a@gmail.com", "Sin internet.")
        .unwrap();
    assert_eq!(t.s.mail_warning(&o).unwrap(), None);
    t.pass(m(1));
    assert!(
        t.s.mail_warning(&o)
            .unwrap()
            .unwrap()
            .contains("Sin internet.")
    );
    assert_eq!(t.s.mail_warning(&t.ana).unwrap(), None, "al barbero no");
    t.s.record_mail(&to("a@gmail.com", 1), &[]).unwrap();
    assert_eq!(t.s.mail_warning(&o).unwrap(), None, "recuperado");

    // Tres días sin correos: conecta bien, pero el reenvío puede estar roto.
    t.pass(Duration::days(3));
    assert_eq!(t.s.mail_warning(&o).unwrap(), None, "PC recién encendido");
    let bad = [mail("<malo>", t.at(), false)];
    t.s.record_mail(&to("a@gmail.com", 1), &bad).unwrap();
    assert!(t.s.mail_warning(&o).unwrap().unwrap().contains("reenvío"));
    let good = [mail("<bueno>", t.at(), true)];
    t.s.record_mail(&to("a@gmail.com", 2), &good).unwrap();
    assert_eq!(t.s.mail_warning(&o).unwrap(), None);
}

#[test]
fn solo_el_responsable_toca_el_correo() {
    let mut t = shop();
    let a = t.ana.clone();
    assert!(t.s.connect_mailbox(&a, "a@gmail.com").is_err());
    assert!(t.s.disconnect_mailbox(&a).is_err());
    assert!(t.s.mail_status(&a).is_err());
    for bad in [
        "",
        "a",
        "a@b",
        "a b@gmail.com",
        "a\"@gmail.com",
        "a@gmail.com\r\nX",
    ] {
        assert!(clean_address(bad).is_err(), "{bad}");
    }
}
