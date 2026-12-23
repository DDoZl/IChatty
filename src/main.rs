mod api;
mod storage;
mod tools;

use axum::{
    http::{header, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
    Router,
};
use rust_embed::RustEmbed;
use std::{net::SocketAddr, sync::Arc};
use tokio::sync::Mutex;
use tracing_subscriber::EnvFilter;

#[derive(RustEmbed)]
#[folder = "static/"]
struct Assets;

#[derive(Clone)]
pub struct AppState {
    pub client: reqwest::Client,
    pub model_lock: Arc<Mutex<()>>,
    pub storage: Arc<Mutex<storage::Storage>>,
    pub logs: Arc<Mutex<Vec<serde_json::Value>>>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tower_http=warn".into()))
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
        .route("/", get(index))
        .route("/api/config", get(api::get_config).post(api::set_config))
        .route("/api/health", get(api::health))
        .route("/api/chat", post(api::chat))
        .route("/api/tools/web", post(api::tool_web))
        .route("/api/tools/url", post(api::tool_url))
        .route("/api/tools/arbol", post(api::tool_arbol))
        .route("/api/tools/github", post(api::tool_github))
        .route("/api/tools/wikipedia", post(api::tool_wikipedia))
        .route("/api/tools/arxiv", post(api::tool_arxiv))
        .route("/api/tools/docs", post(api::tool_docs))
        .route("/api/tools/multi", post(api::tool_multi))
        .route("/api/investigate", post(api::investigate))
        .route("/api/tools/cmd/plan", post(api::tool_cmd_plan))
        .route("/api/tools/cmd/exec", post(api::tool_cmd_exec))
        .route("/api/workspace/list", post(api::workspace_list))
        .route("/api/workspace/read", post(api::workspace_read))
        .route("/api/history", get(api::list_history).post(api::save_history))
        .route("/api/history/:id", get(api::get_history).delete(api::delete_history))
        .route("/api/history/:id/title", post(api::rename_history))
        .route("/api/new_chat", post(api::new_chat))
        .route("/api/logs", get(api::get_logs))
        .fallback(static_handler)
        .with_state(state);

    let port = std::env::var("LOCAL_AI_PORT")
        .or_else(|_| std::env::var("PS4_AI_PORT"))
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3847u16);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(_) => {
            let fallback = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0u16))).await?;
            fallback
        }
    };
    let actual_addr = listener.local_addr()?;
    let url = format!("http://{}", actual_addr);
    println!("IChatty listening on {}", url);

    // Open a dedicated app window if possible.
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

async fn index() -> impl IntoResponse {
    static_handler(Uri::from_static("/index.html")).await
}

async fn static_handler(uri: Uri) -> Response {
    let mut path = uri.path().trim_start_matches('/').to_string();
    if path.is_empty() {
        path = "index.html".to_string();
    }
    match Assets::get(&path) {
        Some(content) => {
            let mime = mime_guess::from_path(&path).first_or_octet_stream();
            ([(header::CONTENT_TYPE, mime.as_ref())], content.data.into_owned()).into_response()
        }
        None => (StatusCode::NOT_FOUND, "Not Found").into_response(),
    }
}
