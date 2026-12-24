use axum::extract::multipart::Multipart;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{get, patch, post, put};
use axum::{Json, Router, middleware};
use haeven_core::catalog::{
    CONSENT_TEXT_VERSION, PAYMENT_METHODS, RECIPE, ServiceInput, TRAIT_MAX_CHARS, TRAITS,
    example_catalog,
};
use haeven_core::clients::{ClientInput, ConsentKind, Consents, Traits};
use haeven_core::photos::{MAX_UPLOAD_BYTES, process_photo};
use haeven_core::users::UserPatch;
use haeven_core::visits::{AppointmentInput, AppointmentStatus, ServicePatch, VisitInput};
use haeven_core::{Error, Role};
use serde::Deserialize;
use serde_json::{Value, json};
use tower_http::services::{ServeDir, ServeFile};

use crate::auth::{self, Auth};
use crate::{ApiError, App, Body, backups, blocking, device, guard, mail};

type Res<T = Json<Value>> = Result<T, ApiError>;

pub fn router(app: App) -> Router {
    let api = Router::new()
        .route("/auth/start", get(auth::start))
        .route("/auth/setup", post(auth::setup))
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me))
        .route("/meta", get(meta))
        .route("/agenda", get(agenda))
        .route("/appointments", post(create_appointment))
        .route("/appointments/{id}", patch(update_appointment))
        .route("/clients", get(search_clients).post(create_client))
        .route(
            "/clients/{id}",
            get(client).patch(update_client).delete(delete_client),
        )
        .route("/clients/{id}/traits", put(update_traits))
        .route("/clients/{id}/consents/{kind}", put(set_consent))
        .route("/clients/{id}/visits", post(create_visit))
        .route("/clients/{id}/topics/done", post(finish_topics))
        .route("/visits/{id}", put(update_visit).delete(delete_visit))
        .route(
            "/clients/{id}/photos",
            post(upload_photo).layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES + 64 * 1024)),
        )
        .route("/clients/{id}/export", get(export_client))
        .route("/photos/{id}", get(photo).delete(delete_photo))
        .route("/users", get(users).post(create_user))
        .route("/users/{id}", patch(update_user))
        .route("/services", get(services))
        .route("/services/{id}", patch(update_service))
        .route("/services/import", post(import_services))
        .route("/services/example", post(import_example))
        .route("/audit", get(audit))
        .route("/backup", get(backups::status).post(backups::run_now))
        .route("/backup/check", post(backups::check))
        .route("/backup/passphrase", post(backups::passphrase))
        .route("/backup/folder", put(backups::set_folder))
        .route(
            "/backup/recover",
            post(backups::recover).layer(DefaultBodyLimit::disable()),
        )
        .route("/device", get(device::status).put(device::update))
        .route(
            "/mail",
            get(mail::status)
                .post(mail::connect)
                .delete(mail::disconnect),
        )
        .route("/mail/check", post(mail::check))
        .fallback(|| async { ApiError::new(StatusCode::NOT_FOUND, "No existe.") });
    let mut r = Router::new().nest("/api", api);
    if let Some(dir) = &app.config.web_dir {
        r = r.fallback_service(ServeDir::new(dir).fallback(ServeFile::new(dir.join("index.html"))));
    }
    r.layer(middleware::from_fn_with_state(app.clone(), guard::guard))
        .with_state(app)
}

fn id_json(id: i64) -> Json<Value> {
    Json(json!({ "id": id }))
}

async fn meta(State(app): State<App>, Auth(_): Auth) -> Res {
    let (services, team) = app.with(|s| Ok((s.services(false)?, s.team()?))).await?;
    let pay: Vec<Value> = PAYMENT_METHODS
        .iter()
        .map(|(k, l)| json!({ "key": k, "label": l }))
        .collect();
    Ok(Json(json!({
        "traits": TRAITS, "traitMaxChars": TRAIT_MAX_CHARS, "recipe": RECIPE, "paymentMethods": pay,
        "consentTextVersion": CONSENT_TEXT_VERSION, "services": services, "team": team,
    })))
}

#[derive(Deserialize)]
struct Day {
    date: Option<chrono::NaiveDate>,
}

async fn agenda(State(app): State<App>, Auth(a): Auth, Query(q): Query<Day>) -> Res {
    app.with(move |s| {
        let day = q.date.unwrap_or_else(|| s.today());
        Ok(Json(
            json!({ "date": day, "today": s.today(), "appointments": s.agenda(&a, day)?, "mailWarning": s.mail_warning(&a)? }),
        ))
    })
    .await
}

async fn create_appointment(
    State(app): State<App>,
    Auth(a): Auth,
    Body(b): Body<AppointmentInput>,
) -> Res {
    app.with(move |s| s.create_appointment(&a, &b))
        .await
        .map(id_json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusBody {
    status: AppointmentStatus,
}

async fn update_appointment(
    State(app): State<App>,
    Auth(a): Auth,
    Path(id): Path<i64>,
    Body(b): Body<StatusBody>,
) -> Res<StatusCode> {
    app.with(move |s| s.set_appointment_status(&a, id, b.status))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Search {
    #[serde(default)]
    q: String,
}

async fn search_clients(
    State(app): State<App>,
    Auth(a): Auth,
    Query(q): Query<Search>,
) -> Res<impl IntoResponse> {
    app.with(move |s| s.search_clients(&a, &q.q))
        .await
        .map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewClient {
    client: ClientInput,
    #[serde(default)]
    consents: Consents,
}

async fn create_client(State(app): State<App>, Auth(a): Auth, Body(b): Body<NewClient>) -> Res {
    app.with(move |s| s.create_client(&a, &b.client, b.consents))
        .await
        .map(id_json)
}

async fn client(
    State(app): State<App>,
    Auth(a): Auth,
    Path(id): Path<i64>,
) -> Res<impl IntoResponse> {
    app.with(move |s| s.client_view(&a, id)).await.map(Json)
}

async fn update_client(
    State(app): State<App>,
    Auth(a): Auth,
    Path(id): Path<i64>,
    Body(b): Body<ClientInput>,
) -> Res<StatusCode> {
    app.with(move |s| s.update_client(&a, id, &b)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_client(
    State(app): State<App>,
    Auth(a): Auth,
    Path(id): Path<i64>,
) -> Res<StatusCode> {
    app.with(move |s| s.delete_client(&a, id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn update_traits(
    State(app): State<App>,
    Auth(a): Auth,
    Path(id): Path<i64>,
    Body(b): Body<Traits>,
) -> Res<impl IntoResponse> {
    app.with(move |s| s.update_traits(&a, id, &b))
        .await
        .map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    granted: bool,
}

async fn set_consent(
    State(app): State<App>,
    Auth(a): Auth,
    Path((id, kind)): Path<(i64, ConsentKind)>,
    Body(b): Body<Grant>,
) -> Res {
    let outcome = app
        .with(move |s| s.set_consent(&a, id, kind, b.granted))
        .await?;
    Ok(Json(json!({ "outcome": outcome })))
}

async fn create_visit(
    State(app): State<App>,
    Auth(a): Auth,
    Path(id): Path<i64>,
    Body(b): Body<VisitInput>,
) -> Res {
    app.with(move |s| s.create_visit(&a, id, &b))
        .await
        .map(id_json)
}

async fn update_visit(
    State(app): State<App>,
    Auth(a): Auth,
    Path(id): Path<i64>,
    Body(b): Body<VisitInput>,
) -> Res<StatusCode> {
    app.with(move |s| s.update_visit(&a, id, &b)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_visit(
    State(app): State<App>,
    Auth(a): Auth,
    Path(id): Path<i64>,
) -> Res<StatusCode> {
    app.with(move |s| s.delete_visit(&a, id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn finish_topics(
    State(app): State<App>,
    Auth(a): Auth,
    Path(id): Path<i64>,
) -> Res<StatusCode> {
    app.with(move |s| s.finish_topics(&a, id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn export_client(
    State(app): State<App>,
    Auth(a): Auth,
    Path(id): Path<i64>,
) -> Res<impl IntoResponse> {
    let data = app.with(move |s| s.export_client(&a, id)).await?;
    let name = format!("attachment; filename=\"cliente-{id}.json\"");
    Ok(([(header::CONTENT_DISPOSITION, name)], Json(data)))
}

async fn upload_photo(
    State(app): State<App>,
    Auth(a): Auth,
    Path(id): Path<i64>,
    mut form: Multipart,
) -> Res {
    // Permiso y consentimiento antes de leer y procesar 20 MB.
    let actor = a.clone();
    app.with(move |s| s.check_photo_upload(&actor, id)).await?;
    let bad = |_| {
        ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "La foto no se ha recibido bien o pesa más de 20 MB.",
        )
    };
    let _slot = app.photo_slots.acquire().await.map_err(Error::internal)?;
    let (mut file, mut visit) = (None, None);
    while let Some(f) = form.next_field().await.map_err(bad)? {
        match f.name() {
            Some("photo") => file = Some(f.bytes().await.map_err(bad)?),
            Some("visitId") => {
                let v = f.text().await.map_err(bad)?;
                visit = Some(
                    v.parse::<i64>()
                        .map_err(|_| Error::invalid("Visita no válida."))?,
                );
            }
            _ => {}
        }
    }
    let file = file.ok_or_else(|| Error::invalid("Falta la foto."))?;
    let photo = blocking(move || process_photo(&file)).await?;
    app.with(move |s| s.add_photo(&a, id, visit, &photo))
        .await
        .map(id_json)
}

#[derive(Deserialize)]
struct Size {
    size: Option<String>,
}

async fn photo(
    State(app): State<App>,
    Auth(a): Auth,
    Path(id): Path<i64>,
    Query(q): Query<Size>,
) -> Res<impl IntoResponse> {
    let bytes = app
        .with(move |s| s.read_photo(&a, id, q.size.as_deref() == Some("thumb")))
        .await?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg")], bytes))
}

async fn delete_photo(
    State(app): State<App>,
    Auth(a): Auth,
    Path(id): Path<i64>,
) -> Res<StatusCode> {
    app.with(move |s| s.delete_photo(&a, id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn users(State(app): State<App>, Auth(a): Auth) -> Res<impl IntoResponse> {
    app.with(move |s| s.users(&a)).await.map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewUser {
    name: String,
    pin: String,
}

async fn create_user(State(app): State<App>, Auth(a): Auth, Body(b): Body<NewUser>) -> Res {
    if a.role != Role::Owner {
        return Err(Error::OwnerOnly.into());
    }
    let hash = auth::hash(&app, b.pin).await?;
    app.with(move |s| s.create_barber(&a, &b.name, &hash))
        .await
        .map(id_json)
}

async fn update_user(
    State(app): State<App>,
    Auth(a): Auth,
    Path(id): Path<i64>,
    Body(b): Body<UserPatch>,
) -> Res<StatusCode> {
    if a.role != Role::Owner {
        return Err(Error::OwnerOnly.into());
    }
    let hash = match b.pin {
        Some(pin) => Some(auth::hash(&app, pin).await?),
        None => None,
    };
    app.with(move |s| s.update_user(&a, id, b.active, hash.as_deref()))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn services(State(app): State<App>, Auth(a): Auth) -> Res<impl IntoResponse> {
    app.with(move |s| {
        s.require_owner(&a)?;
        s.services(true)
    })
    .await
    .map(Json)
}

async fn update_service(
    State(app): State<App>,
    Auth(a): Auth,
    Path(id): Path<i64>,
    Body(b): Body<ServicePatch>,
) -> Res<StatusCode> {
    app.with(move |s| s.update_service(&a, id, &b)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn import_services(
    State(app): State<App>,
    Auth(a): Auth,
    Body(b): Body<Vec<ServiceInput>>,
) -> Res {
    let n = app.with(move |s| s.import_services(&a, &b)).await?;
    Ok(Json(json!({ "imported": n })))
}

async fn import_example(State(app): State<App>, Auth(a): Auth) -> Res {
    let n = app
        .with(move |s| s.import_services(&a, &example_catalog()))
        .await?;
    Ok(Json(json!({ "imported": n })))
}

async fn audit(State(app): State<App>, Auth(a): Auth) -> Res<impl IntoResponse> {
    app.with(move |s| s.audit_rows(&a)).await.map(Json)
}
