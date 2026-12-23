use crate::{api, frontend, storage};
use axum::{routing::get, Router};
use std::{net::SocketAddr, sync::Arc};
use tokio::sync::Mutex;
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
pub struct AppState {
    pub client: reqwest::Client,
    pub model_lock: Arc<Mutex<()>>,
    pub storage: Arc<Mutex<storage::Storage>>,
    pub logs: Arc<Mutex<Vec<serde_json::Value>>>,
}

pub async fn run() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tower_http=warn".into()),
        )
        .init();

    let storage = storage::Storage::load().unwrap_or_default();
    let state = AppState {
        client: reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36")
            .timeout(std::time::Duration::from_secs(120))
            .build()?,
        model_lock: Arc::new(Mutex::new(())),
        storage: Arc::new(Mutex::new(storage)),
        logs: Arc::new(Mutex::new(Vec::new())),
    };

    let app = Router::new()
        .merge(api::router())
        .route("/", get(frontend::index))
        .fallback(frontend::static_handler)
        .with_state(state);

    let port = std::env::var("LOCAL_AI_PORT")
        .or_else(|_| std::env::var("PS4_AI_PORT"))
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3847u16);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(_) => tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0u16))).await?,
    };
    let actual_addr = listener.local_addr()?;
    let url = format!("http://{}", actual_addr);
    println!("IChatty listening on {}", url);

    let url_clone = url.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        open_app_window(&url_clone);
    });

    axum::serve(listener, app).await?;
    Ok(())
}

fn open_app_window(url: &str) {
    let app_arg = format!("--app={}", url);
    let candidates: &[(&str, &[&str])] = &[
        ("google-chrome", &[&app_arg]),
        ("google-chrome-stable", &[&app_arg]),
        ("chromium", &[&app_arg]),
        ("chromium-browser", &[&app_arg]),
        ("brave-browser", &[&app_arg]),
        ("brave", &[&app_arg]),
    ];
    for (bin, args) in candidates {
        if std::process::Command::new(bin)
            .args(*args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_ok()
        {
            return;
        }
    }
    let _ = std::process::Command::new("xdg-open")
        .arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}
