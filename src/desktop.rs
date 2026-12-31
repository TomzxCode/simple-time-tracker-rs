//! Native desktop shell, built with `--features desktop`.
//!
//! The desktop window is a thin webview around the same local Axum server the
//! web version uses. The server binds an ephemeral loopback port and the window
//! loads that address, so both builds share every route, API and asset.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use tauri::{WebviewUrl, WebviewWindowBuilder};

use crate::api::{self, AppState};
use crate::db::Db;

pub fn run(db_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let db = Db::open(db_path)?;
    let state = AppState::new(db);
    let (tx, rx) = mpsc::channel::<SocketAddr>();

    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to build the server runtime");
        runtime.block_on(async move {
            let listener = match tokio::net::TcpListener::bind(("127.0.0.1", 0)).await {
                Ok(listener) => listener,
                Err(err) => {
                    eprintln!("could not bind the local server: {err}");
                    return;
                }
            };
            let addr = listener.local_addr().expect("local address");
            let _ = tx.send(addr);
            tracing::info!("local server listening on http://{addr}");
            if let Err(err) = axum::serve(listener, api::router(state)).await {
                eprintln!("local server stopped: {err}");
            }
        });
    });

    let addr = rx.recv_timeout(Duration::from_secs(15))?;
    let url: tauri::Url = format!("http://{addr}").parse()?;

    tauri::Builder::default()
        .setup(move |app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("Simple Time Tracker")
                .inner_size(1180.0, 860.0)
                .min_inner_size(380.0, 600.0)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())?;
    Ok(())
}
