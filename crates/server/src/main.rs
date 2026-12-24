//! Servidor sin ventana, para desarrollo. La app de escritorio usa la misma librería.
//!
//!   haeven-server                          arranca (HAEVEN_DATA, HAEVEN_WEB, HAEVEN_ADDR)
//!   haeven-server restaurar COPIA CARPETA  pide la frase y restaura en una carpeta vacía

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use haeven_server::{App, Config, FileSecrets, router, spawn_daily_backups, spawn_mail};

type AnyError = Box<dyn std::error::Error>;

fn main() -> Result<(), AnyError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["restaurar", file, target] => {
            eprintln!("Frase de la copia:");
            let mut phrase = String::new();
            std::io::stdin().read_line(&mut phrase)?;
            println!(
                "{:?}",
                haeven_core::backup::restore(file.as_ref(), &phrase, target.as_ref())?
            );
            Ok(())
        }
        [] => tokio::runtime::Runtime::new()?.block_on(serve()),
        _ => Err("Uso: haeven-server [restaurar COPIA CARPETA]".into()),
    }
}

async fn serve() -> Result<(), AnyError> {
    tracing_subscriber::fmt::init();
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.into());
    let data = PathBuf::from(env("HAEVEN_DATA", "data"));
    let store = haeven_core::Store::open(&data)?;
    let addr: SocketAddr = env("HAEVEN_ADDR", "127.0.0.1:4600").parse()?;
    let app = App::new(
        store,
        Config {
            web_dir: Some(env("HAEVEN_WEB", "web/dist").into()),
            secrets: Arc::new(FileSecrets(data)),
            mail: Arc::new(haeven_server::mailbox::Gmail),
            port: addr.port(),
            desktop: None,
        },
    );
    spawn_daily_backups(app.clone());
    spawn_mail(app.clone());
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("http://{}", listener.local_addr()?);
    haeven_server::serve(listener, router(app)).await?;
    Ok(())
}
