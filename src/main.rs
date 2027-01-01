// Hide the console window when the desktop app starts on Windows.
#![cfg_attr(
    all(windows, not(debug_assertions), feature = "desktop"),
    windows_subsystem = "windows"
)]

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use simple_time_tracker::api::{self, AppState};
use simple_time_tracker::db::Db;

const HELP: &str = "\
Simple Time Tracker

Usage: simple-time-tracker [OPTIONS]

Options:
  --host <HOST>   Address to listen on (default: 127.0.0.1, env: HOST)
  --port <PORT>   Port to listen on (default: 3000, env: PORT)
  --db <PATH>     SQLite database file (default: simple-time-tracker.db, env: STT_DB)
  --open          Open the web app in the default browser after starting
  --web           Force web server mode in a desktop build
  --version       Print the version
  -h, --help      Print this help

Environment:
  PORT, HOST, STT_DB, RUST_LOG
";

struct Args {
    host: String,
    port: u16,
    db_path: PathBuf,
    open: bool,
    #[allow(dead_code)]
    web: bool,
}

fn parse_args() -> Result<Option<Args>, String> {
    let mut host = std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let mut port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3000);
    let mut db_path = std::env::var("STT_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("simple-time-tracker.db"));
    let mut open = false;
    let mut web = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(None);
            }
            "--version" | "-V" => {
                println!("simple-time-tracker {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--open" => open = true,
            "--web" => web = true,
            "--host" => {
                host = args.next().ok_or("--host requires a value")?;
            }
            "--port" => {
                port = args
                    .next()
                    .ok_or("--port requires a value")?
                    .parse()
                    .map_err(|_| "--port must be a number between 0 and 65535")?;
            }
            "--db" => {
                db_path = PathBuf::from(args.next().ok_or("--db requires a value")?);
            }
            other => {
                if let Some(value) = other.strip_prefix("--host=") {
                    host = value.to_string();
                } else if let Some(value) = other.strip_prefix("--port=") {
                    port = value
                        .parse()
                        .map_err(|_| "--port must be a number between 0 and 65535")?;
                } else if let Some(value) = other.strip_prefix("--db=") {
                    db_path = PathBuf::from(value);
                } else {
                    return Err(format!("unknown argument: {other}\n\n{HELP}"));
                }
            }
        }
    }
    Ok(Some(Args {
        host,
        port,
        db_path,
        open,
        web,
    }))
}

fn open_browser(url: &str) {
    #[cfg(target_os = "macos")]
    let command = ("open", vec![url.to_string()]);
    #[cfg(target_os = "windows")]
    let command = (
        "cmd",
        vec![
            "/C".to_string(),
            "start".to_string(),
            String::new(),
            url.to_string(),
        ],
    );
    #[cfg(all(unix, not(target_os = "macos")))]
    let command = ("xdg-open", vec![url.to_string()]);
    match std::process::Command::new(command.0)
        .args(command.1)
        .spawn()
    {
        Ok(_) => {}
        Err(err) => {
            eprintln!("could not open the browser automatically: {err}\nOpen {url} manually.")
        }
    }
}

fn init_logging() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

fn run_web(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    let ip: IpAddr = args
        .host
        .parse()
        .map_err(|_| format!("invalid host: {}", args.host))?;
    let addr = SocketAddr::new(ip, args.port);
    let db = Db::open(&args.db_path)?;
    let state = AppState::new(db);
    let open = args.open;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let listener = tokio::net::TcpListener::bind(addr).await?;
        let local = listener.local_addr()?;
        let url = format!("http://{local}");
        tracing::info!("Simple Time Tracker is running at {url}");
        tracing::info!("Database: {}", args.db_path.display());
        if open {
            open_browser(&url);
        }
        axum::serve(listener, api::router(state))
            .with_graceful_shutdown(async {
                let _ = tokio::signal::ctrl_c().await;
                tracing::info!("shutting down");
            })
            .await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    })
}

fn main() {
    init_logging();
    let args = match parse_args() {
        Ok(Some(args)) => args,
        Ok(None) => return,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };

    #[cfg(feature = "desktop")]
    {
        if !args.web {
            if let Err(err) = simple_time_tracker::desktop::run(&args.db_path) {
                eprintln!("desktop mode failed to start: {err}");
                std::process::exit(1);
            }
            return;
        }
    }

    if let Err(err) = run_web(args) {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}
