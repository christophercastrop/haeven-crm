//! App de escritorio: arranca el servidor en este mismo proceso y lo enseña en una ventana.
//! La ventana es un navegador más: usa la API HTTP con los mismos controles que el móvil y no recibe
//! ningún permiso de Tauri.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::error::Error as StdError;
use std::fs::File;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use haeven_core::Store;
use haeven_server::{
    App, Config, Desktop, Secrets, router, spawn_daily_backups, spawn_mail, spawn_notices,
};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_notification::NotificationExt;

type AnyError = Box<dyn StdError>;

const NAME: &str = "Haeven CRM";
const PORT: u16 = 4600;
/// Argumento con el que Windows la abre al encender: empieza en la bandeja.
const HIDDEN: &str = "--oculta";

fn main() {
    let hidden = std::env::args().any(|a| a == HIDDEN);
    let result = tauri::Builder::default()
        // Va el primero: una segunda apertura enseña la que ya hay y termina aquí.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        // El nombre coincide con el del producto para que el desinstalador quite la entrada.
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .app_name(NAME)
                .arg(HIDDEN)
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        .setup(move |app| {
            if let Err(e) = start(app.handle(), hidden) {
                tracing::error!("no arranca: {e}");
                fatal(&e.to_string());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                first_hide(window.app_handle());
            }
        })
        .run(tauri::generate_context!());
    if let Err(e) = result {
        tracing::error!("ventana: {e}");
        fatal(
            "Windows no ha podido abrir la ventana. Reinicia el PC y, si sigue igual, vuelve a instalar la app.",
        );
    }
}

fn fatal(text: &str) -> ! {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(NAME)
        .set_description(text)
        .show();
    std::process::exit(1);
}

/// Fuera de la carpeta del identificador, que es la que borra la casilla «eliminar datos» del desinstalador.
fn data_dir(app: &AppHandle) -> Result<PathBuf, AnyError> {
    #[cfg(debug_assertions)]
    if let Ok(d) = std::env::var("HAEVEN_DATA") {
        return Ok(d.into());
    }
    Ok(app.path().local_data_dir()?.join(NAME))
}

fn start_log(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join("registro.log");
    if path.metadata().is_ok_and(|m| m.len() > 1_000_000) {
        let _ = std::fs::rename(&path, dir.join("registro.anterior.log"));
    }
    let file = File::options().create(true).append(true).open(path)?;
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(Mutex::new(file))
        .init();
    Ok(())
}

fn listen() -> Result<TcpListener, AnyError> {
    let busy = |e| {
        tracing::error!("puerto {PORT}: {e}");
        format!(
            "Otro programa está usando el puerto {PORT} y la app no puede arrancar. Reinicia el PC y ábrela antes que otros programas."
        )
    };
    // En Windows se puede escuchar en «todas» aunque otro programa tenga ya 127.0.0.1, y la ventana hablaría con él.
    drop(TcpListener::bind((Ipv4Addr::LOCALHOST, PORT)).map_err(busy)?);
    let l = TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT)).map_err(busy)?;
    l.set_nonblocking(true)?;
    Ok(l)
}

fn start(app: &AppHandle, hidden: bool) -> Result<(), AnyError> {
    let data = data_dir(app)?;
    start_log(&data).map_err(|e| format!("No se puede escribir en {}: {e}", data.display()))?;
    tracing::info!("versión {}", env!("CARGO_PKG_VERSION"));
    let listener = listen()?;
    let store = Store::open(&data).map_err(|e| {
        tracing::error!("datos: {e:?}");
        format!(
            "No se pueden abrir los datos. No los borres ni reinstales nada.\n\n{e}\n\nCarpeta: {}",
            data.display()
        )
    })?;

    // Solo la primera vez: después manda lo que se elija en Ajustes.
    if !cfg!(debug_assertions) && store.setting("arranque")?.is_none() {
        match app.autolaunch().enable() {
            Ok(()) => store.set_setting("arranque", "1")?,
            Err(e) => tracing::error!("arranque con Windows: {e}"),
        }
    }

    let config = Config {
        web_dir: Some(web_dir(app)?),
        secrets: secrets(&data),
        mail: Arc::new(haeven_server::mailbox::Gmail),
        port: PORT,
        desktop: Some(Arc::new(Pc(app.clone()))),
    };
    let server = App::new(store, config);
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        spawn_daily_backups(server.clone());
        spawn_mail(server.clone());
        spawn_notices(server.clone(), move |n| {
            notify(
                &handle,
                &format!("{} · {}", n.time, n.name),
                "Toca para abrir la agenda.",
            )
        });
        let run = async {
            let l = tokio::net::TcpListener::from_std(listener)?;
            haeven_server::serve(l, router(server)).await
        };
        if let Err(e) = run.await {
            tracing::error!("servidor: {e}");
            std::process::exit(1);
        }
    });

    tray(app)?;
    let handle = app.clone();
    app.notification().on_action(move |_| show(&handle))?;

    let own = SocketAddr::from((Ipv4Addr::LOCALHOST, PORT));
    WebviewWindowBuilder::new(
        app,
        "main",
        WebviewUrl::External(format!("http://{own}").parse()?),
    )
    .title(NAME)
    .inner_size(1280.0, 820.0)
    .min_inner_size(380.0, 600.0)
    .maximized(true)
    .visible(!hidden)
    .background_color(tauri::window::Color(15, 14, 12, 255))
    .on_page_load(|_, p| {
        if p.event() == PageLoadEvent::Finished {
            tracing::info!("pantalla cargada");
        }
    })
    .on_navigation(move |u| {
        u.scheme() == "http" && u.host_str() == Some("127.0.0.1") && u.port() == Some(PORT)
    })
    .build()?;
    Ok(())
}

fn web_dir(app: &AppHandle) -> Result<PathBuf, AnyError> {
    let dir = app.path().resource_dir()?.join("web");
    if !dir.join("index.html").is_file() {
        return Err(
            "La instalación está incompleta. Vuelve a instalar la app: los datos no se pierden."
                .into(),
        );
    }
    Ok(dir)
}

fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "abrir", "Abrir", true, None::<&str>)?;
    let quit = MenuItem::with_id(
        app,
        "salir",
        "Salir (el móvil dejará de funcionar)",
        true,
        None::<&str>,
    )?;
    let mut tray = TrayIconBuilder::new()
        .tooltip(NAME)
        .menu(&Menu::with_items(app, &[&open, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "abrir" => show(app),
            "salir" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                show(tray.app_handle());
            }
        });
    if let Some(i) = app.default_window_icon() {
        tray = tray.icon(i.clone());
    }
    tray.build(app)?;
    Ok(())
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        tracing::error!("aviso: {e}");
    }
}

/// La primera vez que se cierra la ventana en cada arranque, se explica que sigue abierta.
fn first_hide(app: &AppHandle) {
    static TOLD: std::sync::Once = std::sync::Once::new();
    TOLD.call_once(|| {
        notify(
            app,
            "La app sigue abierta",
            "Está junto al reloj. Así el móvil y los avisos siguen funcionando.",
        )
    });
}

struct Pc(AppHandle);

impl Desktop for Pc {
    fn autostart(&self) -> haeven_core::Result<bool> {
        self.0
            .autolaunch()
            .is_enabled()
            .map_err(haeven_core::Error::internal)
    }
    fn set_autostart(&self, on: bool) -> haeven_core::Result<()> {
        let a = self.0.autolaunch();
        if on { a.enable() } else { a.disable() }.map_err(haeven_core::Error::internal)
    }
}

#[cfg(not(windows))]
fn secrets(data: &Path) -> Arc<dyn Secrets> {
    Arc::new(haeven_server::FileSecrets(data.to_owned()))
}

#[cfg(windows)]
fn secrets(_: &Path) -> Arc<dyn Secrets> {
    Arc::new(Vault)
}

/// Administrador de credenciales de Windows, cifrado con la cuenta del usuario.
#[cfg(windows)]
struct Vault;

#[cfg(windows)]
impl Vault {
    fn get(key: &str) -> haeven_core::Result<Option<String>> {
        match keyring::Entry::new(NAME, key).and_then(|e| e.get_password()) {
            Ok(p) => Ok(Some(p)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(haeven_core::Error::internal(e)),
        }
    }
    fn set(key: &str, value: Option<&str>) -> haeven_core::Result<()> {
        let done = keyring::Entry::new(NAME, key).and_then(|e| match value {
            Some(v) => e.set_password(v),
            None => e.delete_credential(),
        });
        match done {
            Err(keyring::Error::NoEntry) if value.is_none() => Ok(()),
            r => r.map_err(haeven_core::Error::internal),
        }
    }
}

#[cfg(windows)]
impl Secrets for Vault {
    fn passphrase(&self) -> haeven_core::Result<Option<String>> {
        Self::get("copias")
    }
    fn set_passphrase(&self, value: &str) -> haeven_core::Result<()> {
        Self::set("copias", Some(value))
    }
    fn mail_password(&self) -> haeven_core::Result<Option<String>> {
        Self::get("correo")
    }
    fn set_mail_password(&self, value: Option<&str>) -> haeven_core::Result<()> {
        Self::set("correo", value)
    }
}
