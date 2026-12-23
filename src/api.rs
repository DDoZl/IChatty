use crate::{
    app::AppState,
    storage::{self, now_ts, trim_to_chars, Conversation, MAX_CONTEXT_CHARS},
    tools,
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{convert::Infallible, time::Duration};
use utoipa::{OpenApi, ToSchema};
use utoipa_swagger_ui::SwaggerUi;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/config", get(get_config).post(set_config))
        .route("/api/health", get(health))
        .route("/api/chat", post(chat))
        .route("/api/tools/web", post(tool_web))
        .route("/api/tools/url", post(tool_url))
        .route("/api/tools/arbol", post(tool_arbol))
        .route("/api/tools/github", post(tool_github))
        .route("/api/tools/wikipedia", post(tool_wikipedia))
        .route("/api/tools/arxiv", post(tool_arxiv))
        .route("/api/tools/docs", post(tool_docs))
        .route("/api/tools/multi", post(tool_multi))
        .route("/api/investigate", post(investigate))
        .route("/api/tools/cmd/plan", post(tool_cmd_plan))
        .route("/api/tools/cmd/exec", post(tool_cmd_exec))
        .route("/api/workspace/list", post(workspace_list))
        .route("/api/workspace/read", post(workspace_read))
        .route("/api/history", get(list_history).post(save_history))
        .route("/api/history/:id", get(get_history).delete(delete_history))
        .route("/api/history/:id/title", post(rename_history))
        .route("/api/new_chat", post(new_chat))
        .route("/api/logs", get(get_logs))
        .merge(SwaggerUi::new("/swagger-ui").url("/api-docs/openapi.json", ApiDoc::openapi()))
}

#[derive(OpenApi)]
#[openapi(
    paths(
        get_config,
        set_config,
        health,
        chat,
        tool_web,
        tool_url,
        tool_arbol,
        tool_github,
        tool_wikipedia,
        tool_arxiv,
        tool_docs,
        tool_multi,
        investigate,
        tool_cmd_plan,
        tool_cmd_exec,
        workspace_list,
        workspace_read,
        list_history,
        save_history,
        get_history,
        delete_history,
        rename_history,
        new_chat,
        get_logs
    ),
    components(schemas(
        storage::AppConfig,
        storage::SystemProfile,
        storage::ChatMessage,
        Conversation,
        ToolResultItemSchema,
        EvidenceSourceSchema,
        ToolResponseSchema,
        CommandPlanSchema,
        CommandExecutionSchema,
        ConfigUpdate,
        ToolQuery,
        MultiQuery,
        InvestigateReq,
        CmdPlanReq,
        CmdExecReq,
        WorkspaceListReq,
        WorkspaceReadReq,
        SaveHistoryReq,
        RenameHistoryReq,
        ChatRequest,
        ClientMessage,
        ApiErrorResponse,
        ConfigReadResponse,
        ConfigWriteResponse,
        HealthResponse,
        WorkspaceListResponse,
        WorkspaceReadResponse,
        HistorySummary,
        HistoryListResponse,
        ConversationResponse,
        DeleteHistoryResponse,
        SimpleOkResponse,
        RenameHistoryResponse,
        NewChatResponse,
        LogsResponse
    )),
    tags(
        (name = "config", description = "Application configuration"),
        (name = "health", description = "Local model availability"),
        (name = "chat", description = "Chat and investigation streams"),
        (name = "tools", description = "Research and command tools"),
        (name = "workspace", description = "Per-conversation workspace files"),
        (name = "history", description = "Conversation history"),
        (name = "logs", description = "In-memory request logs")
    )
)]
pub struct ApiDoc;

#[derive(Serialize, ToSchema)]
pub struct ApiErrorResponse {
    pub ok: bool,
    pub error: String,
}

#[derive(Serialize, ToSchema)]
pub struct ConfigReadResponse {
    pub config: storage::AppConfig,
    pub active_conversation_id: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct ConfigWriteResponse {
    pub ok: bool,
    pub config: storage::AppConfig,
}

#[derive(Serialize, ToSchema)]
pub struct HealthResponse {
    pub ok: bool,
    pub status: String,
    pub busy: bool,
    #[schema(value_type = u64)]
    pub latency_ms: u128,
    pub api_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct WorkspaceListResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct WorkspaceReadResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct HistorySummary {
    pub id: String,
    pub title: String,
    pub title_custom: bool,
    pub created_at: u64,
    pub updated_at: u64,
    pub message_count: usize,
}

#[derive(Serialize, ToSchema)]
pub struct HistoryListResponse {
    pub ok: bool,
    pub active_conversation_id: Option<String>,
    pub items: Vec<HistorySummary>,
}

#[derive(Serialize, ToSchema)]
pub struct ConversationResponse {
    pub ok: bool,
    pub conversation: Conversation,
}

#[derive(Serialize, ToSchema)]
pub struct DeleteHistoryResponse {
    pub ok: bool,
    pub active_conversation_id: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct SimpleOkResponse {
    pub ok: bool,
}

#[derive(Serialize, ToSchema)]
pub struct RenameHistoryResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct NewChatResponse {
    pub ok: bool,
    pub conversation: Conversation,
}

#[derive(Serialize, ToSchema)]
pub struct LogsResponse {
    pub ok: bool,
    pub items: Vec<Value>,
}

#[allow(dead_code)]
#[derive(ToSchema)]
pub struct ToolResultItemSchema {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

#[allow(dead_code)]
#[derive(ToSchema)]
pub struct EvidenceSourceSchema {
    pub id: String,
    pub title: String,
    pub url: String,
    pub domain: String,
    pub snippet: String,
    pub extract: String,
    pub kind: String,
}

#[allow(dead_code)]
#[derive(ToSchema)]
pub struct ToolResponseSchema {
    pub ok: bool,
    pub tool: String,
    pub query: String,
    pub context: String,
    pub items: Vec<ToolResultItemSchema>,
    pub sources: Option<Vec<EvidenceSourceSchema>>,
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(ToSchema)]
pub struct CommandPlanSchema {
    pub command: String,
    pub shell: String,
    pub note: String,
}

#[allow(dead_code)]
#[derive(ToSchema)]
pub struct CommandExecutionSchema {
    pub ok: bool,
    pub command: String,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ConfigUpdate {
    /// Local AI API base URL. Clients may send either `api_url` or the legacy `ps4_url`.
    #[serde(alias = "ps4_url")]
    pub api_url: Option<String>,
    pub library_path: Option<String>,
    pub system_profile: Option<String>,
    pub system_profiles: Option<Vec<storage::SystemProfile>>,
    pub search_mode: Option<String>,
    pub multi_sources: Option<Vec<String>>,
    pub reasoning_mode: Option<String>,
}

#[utoipa::path(get, path = "/api/config", tag = "config", responses((status = 200, description = "Current configuration and active conversation", body = ConfigReadResponse)))]
pub async fn get_config(State(state): State<AppState>) -> impl IntoResponse {
    let st = state.storage.lock().await;
    Json(ConfigReadResponse {
        config: st.config.clone(),
        active_conversation_id: st.active_conversation_id.clone(),
    })
}

#[utoipa::path(post, path = "/api/config", tag = "config", request_body = ConfigUpdate, responses((status = 200, description = "Configuration saved", body = ConfigWriteResponse), (status = 500, description = "Configuration could not be saved", body = ApiErrorResponse)))]
pub async fn set_config(
    State(state): State<AppState>,
    Json(payload): Json<ConfigUpdate>,
) -> impl IntoResponse {
    let mut st = state.storage.lock().await;
    if let Some(url) = payload.api_url {
        let u = url.trim().trim_end_matches('/').to_string();
        if !u.is_empty() {
            st.config.api_url = u;
        }
    }
    if let Some(path) = payload.library_path {
        let p = path.trim().to_string();
        if !p.is_empty() {
            st.config.library_path = p;
        }
    }
    if let Some(profile) = payload.system_profile {
        st.config.system_profile = profile;
    }
    if let Some(profiles) = payload.system_profiles {
        if !profiles.is_empty() {
            // Keep prompts short-ish but don't hard fail; just accept.
            // Avatars can be a short emoji, an image URL, or a small data:image URL.
            st.config.system_profiles = profiles
                .into_iter()
                .map(|mut p| {
                    p.name = p.name.trim().chars().take(60).collect();
                    p.prompt = p.prompt.trim().to_string();
                    p.avatar = p
                        .avatar
                        .as_deref()
                        .map(str::trim)
                        .filter(|a| !a.is_empty())
                        .filter(|a| {
                            (a.starts_with("data:image/") && a.len() <= 200_000)
                                || (a.len() <= 2048
                                    && (a.starts_with("http://") || a.starts_with("https://")))
                                || a.chars().count() <= 16
                        })
                        .map(str::to_string);
                    p
                })
                .filter(|p| !p.name.is_empty() && !p.prompt.is_empty())
                .collect();
            let mut seen = std::collections::HashSet::new();
            st.config
                .system_profiles
                .retain(|p| seen.insert(p.name.clone()));
            if st.config.system_profiles.is_empty() {
                st.config.system_profiles = storage::AppConfig::default().system_profiles;
            }
            if !st
                .config
                .system_profiles
                .iter()
                .any(|p| p.name == st.config.system_profile)
            {
                st.config.system_profile = st.config.system_profiles[0].name.clone();
            }
        }
    }
    if let Some(mode) = payload.search_mode {
        let m = mode.trim().to_lowercase();
        if [
            "auto",
            "web",
            "github",
            "wikipedia",
            "arxiv",
            "docs",
            "arbol",
            "multi",
        ]
        .contains(&m.as_str())
        {
            st.config.search_mode = m;
        }
    }
    if let Some(ms) = payload.multi_sources {
        let cleaned: Vec<String> = ms
            .into_iter()
            .map(|x| x.trim().to_lowercase())
            .filter(|x| {
                ["web", "github", "wikipedia", "arxiv", "docs", "arbol"].contains(&x.as_str())
            })
            .collect();
        if !cleaned.is_empty() {
            st.config.multi_sources = cleaned;
        }
    }
    if let Some(rm) = payload.reasoning_mode {
        let rm = rm.trim().to_lowercase();
        if ["auto", "off", "on"].contains(&rm.as_str()) {
            st.config.reasoning_mode = rm;
        }
    }
    if let Err(e) = st.save() {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiErrorResponse {
                ok: false,
                error: e.to_string(),
            }),
        )
            .into_response();
    }
    Json(ConfigWriteResponse {
        ok: true,
        config: st.config.clone(),
    })
    .into_response()
}

#[utoipa::path(get, path = "/api/health", tag = "health", responses((status = 200, description = "Local model reachability and server status", body = HealthResponse)))]
pub async fn health(State(state): State<AppState>) -> impl IntoResponse {
    let (api_url, busy) = {
        let st = state.storage.lock().await;
        let busy = state.model_lock.try_lock().is_err();
        (st.config.api_url.clone(), busy)
    };
    let url = format!("{}/models", api_url.trim_end_matches('/'));
    let start = std::time::Instant::now();
    let resp = state
        .client
        .get(&url)
        .timeout(Duration::from_secs(3))
        .send()
        .await;
    let latency_ms = start.elapsed().as_millis();
    match resp {
        Ok(r) if r.status().is_success() => {
            let body: Value = r.json().await.unwrap_or(json!({}));
            let model = body
                .get("data")
                .and_then(|d| d.as_array())
                .and_then(|a| a.first())
                .and_then(|m| m.get("id"))
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string();
            Json(HealthResponse {
                ok: true,
                status: if busy { "busy" } else { "ready" }.to_string(),
                busy,
                latency_ms,
                api_url,
                model: Some(model),
                error: None,
            })
            .into_response()
        }
        Ok(r) => Json(HealthResponse {
            ok: false,
            status: "error".to_string(),
            busy,
            latency_ms,
            api_url,
            model: None,
            error: Some(format!("HTTP {}", r.status())),
        })
        .into_response(),
        Err(e) => Json(HealthResponse {
            ok: false,
            status: "offline".to_string(),
            busy,
            latency_ms,
            api_url,
            model: None,
            error: Some(e.to_string()),
        })
        .into_response(),
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ToolQuery {
    pub query: String,
    #[serde(default)]
    pub library_path: Option<String>,
}

#[utoipa::path(post, path = "/api/tools/web", tag = "tools", request_body = ToolQuery, responses((status = 200, description = "Web search evidence", body = ToolResponseSchema)))]
pub async fn tool_web(
    State(state): State<AppState>,
    Json(payload): Json<ToolQuery>,
) -> impl IntoResponse {
    let res = tools::tool_web(&state.client, &payload.query).await;
    Json(res)
}

#[utoipa::path(post, path = "/api/tools/url", tag = "tools", request_body = ToolQuery, responses((status = 200, description = "Extracted page content", body = ToolResponseSchema)))]
pub async fn tool_url(
    State(state): State<AppState>,
    Json(payload): Json<ToolQuery>,
) -> impl IntoResponse {
    let res = tools::tool_url(&state.client, &payload.query).await;
    Json(res)
}

#[utoipa::path(post, path = "/api/tools/arbol", tag = "tools", request_body = ToolQuery, responses((status = 200, description = "Local library search evidence", body = ToolResponseSchema)))]
pub async fn tool_arbol(
    State(state): State<AppState>,
    Json(payload): Json<ToolQuery>,
) -> impl IntoResponse {
    let lib = if let Some(p) = payload.library_path {
        p
    } else {
        let st = state.storage.lock().await;
        st.config.library_path.clone()
    };
    let res = tools::tool_arbol(&lib, &payload.query).await;
    Json(res)
}

#[utoipa::path(post, path = "/api/tools/github", tag = "tools", request_body = ToolQuery, responses((status = 200, description = "GitHub repository evidence", body = ToolResponseSchema)))]
pub async fn tool_github(
    State(state): State<AppState>,
    Json(payload): Json<ToolQuery>,
) -> impl IntoResponse {
    let res = tools::tool_github(&state.client, &payload.query).await;
    Json(res)
}

#[utoipa::path(post, path = "/api/tools/wikipedia", tag = "tools", request_body = ToolQuery, responses((status = 200, description = "Wikipedia evidence", body = ToolResponseSchema)))]
pub async fn tool_wikipedia(
    State(state): State<AppState>,
    Json(payload): Json<ToolQuery>,
) -> impl IntoResponse {
    let res = tools::tool_wikipedia(&state.client, &payload.query).await;
    Json(res)
}

#[utoipa::path(post, path = "/api/tools/arxiv", tag = "tools", request_body = ToolQuery, responses((status = 200, description = "arXiv evidence", body = ToolResponseSchema)))]
pub async fn tool_arxiv(
    State(state): State<AppState>,
    Json(payload): Json<ToolQuery>,
) -> impl IntoResponse {
    let res = tools::tool_arxiv(&state.client, &payload.query).await;
    Json(res)
}

#[utoipa::path(post, path = "/api/tools/docs", tag = "tools", request_body = ToolQuery, responses((status = 200, description = "Technical documentation search evidence", body = ToolResponseSchema)))]
pub async fn tool_docs(
    State(state): State<AppState>,
    Json(payload): Json<ToolQuery>,
) -> impl IntoResponse {
    let res = tools::tool_docs(&state.client, &payload.query).await;
    Json(res)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MultiQuery {
    pub query: String,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub library_path: Option<String>,
}

#[utoipa::path(post, path = "/api/tools/multi", tag = "tools", request_body = MultiQuery, responses((status = 200, description = "Combined multi-source evidence", body = ToolResponseSchema)))]
pub async fn tool_multi(
    State(state): State<AppState>,
    Json(payload): Json<MultiQuery>,
) -> impl IntoResponse {
    let lib = if let Some(p) = payload.library_path {
        p
    } else {
        let st = state.storage.lock().await;
        st.config.library_path.clone()
    };
    let sources = if payload.sources.is_empty() {
        let st = state.storage.lock().await;
        st.config.multi_sources.clone()
    } else {
        payload.sources
    };
    let res = tools::tool_multi(&state.client, &lib, &payload.query, &sources).await;
    Json(res)
}

#[utoipa::path(get, path = "/api/logs", tag = "logs", responses((status = 200, description = "Recent in-memory request log entries", body = LogsResponse)))]
pub async fn get_logs(State(state): State<AppState>) -> impl IntoResponse {
    let logs = state.logs.lock().await;
    Json(json!({"ok": true, "items": logs.clone()}))
}

pub async fn push_log(state: &AppState, entry: Value) {
    let mut logs = state.logs.lock().await;
    logs.push(entry);
    if logs.len() > 200 {
        let drop_n = logs.len() - 200;
        logs.drain(0..drop_n);
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct InvestigateReq {
    pub kind: String, // web | github | url | arbol
    pub query: String,
    #[serde(default)]
    pub library_path: Option<String>,
}

#[utoipa::path(post, path = "/api/investigate", tag = "chat", request_body = InvestigateReq, responses((status = 200, description = "SSE events: status, results, source, source_error, done, error", content_type = "text/event-stream", body = String)))]
pub async fn investigate(
    State(state): State<AppState>,
    Json(payload): Json<InvestigateReq>,
) -> Response {
    let client = state.client.clone();
    let library_path = if let Some(p) = payload.library_path.clone() {
        p
    } else {
        let st = state.storage.lock().await;
        st.config.library_path.clone()
    };
    let kind = payload.kind.clone();
    let query = payload.query.clone();
    let multi_sources_cfg = {
        let st = state.storage.lock().await;
        st.config.multi_sources.clone()
    };

    let stream = async_stream::stream! {
        let q = query.trim().to_string();
        if q.is_empty() { yield Ok::<Event, Infallible>(sse_event("error", json!({"message":"Empty query"}))); return; }

        if kind == "web" {
            yield Ok::<Event, Infallible>(sse_event("status", json!({"phase":"search","message": format!("Searching DuckDuckGo: {}", q), "url": format!("https://html.duckduckgo.com/html/?q={}", urlencoding::encode(&q))})));
            let search_res = match tools::search_duckduckgo(&client, &q, 6).await {
                Ok(items) if !items.is_empty() => Ok(items),
                Ok(_) => {
                    let simplified: String = q.split_whitespace().take(8).collect::<Vec<_>>().join(" ");
                    yield Ok::<Event, Infallible>(sse_event("status", json!({"phase":"search","message": format!("No results, retrying with: {}", simplified), "url": format!("https://html.duckduckgo.com/html/?q={}", urlencoding::encode(&simplified))})));
                    tools::search_duckduckgo(&client, &simplified, 6).await
                }
                Err(e) => Err(e),
            };
            match search_res {
                Ok(items) => {
                    let mut selected = Vec::new();
                    let mut seen = std::collections::HashSet::new();
                    for it in items.iter() {
                        let norm = tools::normalize_result_url(&it.url);
                        if norm.is_empty() || seen.contains(&norm) { continue; }
                        seen.insert(norm.clone());
                        selected.push(tools::WebResult { title: it.title.clone(), url: norm, snippet: it.snippet.clone() });
                        if selected.len() >= 4 { break; }
                    }
                    yield Ok::<Event, Infallible>(sse_event("results", json!({"tool":"web","query": q, "items": selected})));
                    let mut sources: Vec<tools::EvidenceSource> = Vec::new();
                    let fetch_n = selected.len().min(3);
                    for (idx, item) in selected.iter().take(fetch_n).enumerate() {
                        let id = format!("S{}", idx + 1);
                        yield Ok::<Event, Infallible>(sse_event("status", json!({"phase":"reading","message": format!("Reading source {}: {}", id, item.title), "url": item.url, "id": id})));
                        match tools::fetch_and_clean(&client, &item.url).await {
                            Ok((title, text)) => {
                                let extract = tools::pick_relevant_extract(&text, &q, 1800);
                                let src = tools::EvidenceSource { id: id.clone(), title: if title.is_empty() { item.title.clone() } else { title }, url: item.url.clone(), domain: tools::domain_of(&item.url), snippet: item.snippet.clone(), extract, kind: "web".into() };
                                yield Ok::<Event, Infallible>(sse_event("source", json!(src))); sources.push(src);
                            }
                            Err(e) => {
                                let src = tools::EvidenceSource { id: id.clone(), title: item.title.clone(), url: item.url.clone(), domain: tools::domain_of(&item.url), snippet: item.snippet.clone(), extract: item.snippet.clone(), kind: "web".into() };
                                yield Ok::<Event, Infallible>(sse_event("source_error", json!({"id": id, "url": item.url, "error": e.to_string()}))); sources.push(src);
                            }
                        }
                    }
                    for (j, item) in selected.iter().skip(fetch_n).enumerate() { let id = format!("S{}", fetch_n + j + 1); sources.push(tools::EvidenceSource { id, title: item.title.clone(), url: item.url.clone(), domain: tools::domain_of(&item.url), snippet: item.snippet.clone(), extract: String::new(), kind: "web-ref".into() }); }
                    let header = format!("WEB RESEARCH (DuckDuckGo + source reading) for: {}", q);
                    let extra = format!("Reviewed {} result(s) and read {} source(s) in depth.", selected.len(), fetch_n);
                    let context = tools::build_context(&header, &sources, &extra);
                    yield Ok::<Event, Infallible>(sse_event("done", json!(tools::ToolResponse { ok: true, tool: "web".into(), query: q, context, items: selected, sources, error: None })));
                }
                Err(e) => { yield Ok::<Event, Infallible>(sse_event("error", json!({"message": format!("Web search error: {}", e)}))); }
            }
        } else if kind == "github" {
            yield Ok::<Event, Infallible>(sse_event("status", json!({"phase":"search","message": format!("Searching GitHub: {}", q), "url": format!("https://github.com/search?q={}&type=repositories", urlencoding::encode(&q))})));
            match tools::search_github_repos(&client, &q).await {
                Ok(repos) => {
                    let items: Vec<tools::WebResult> = repos.iter().take(4).map(|r| tools::WebResult { title: r.full_name.clone(), url: r.html_url.clone(), snippet: format!("⭐ {} · {}", r.stars, r.description.clone().unwrap_or_default()) }).collect();
                    yield Ok::<Event, Infallible>(sse_event("results", json!({"tool":"github","query": q, "items": items})));
                    let mut sources: Vec<tools::EvidenceSource> = Vec::new();
                    for (i, repo) in repos.iter().take(4).enumerate() {
                        let id = format!("S{}", i + 1);
                        let mut extract = String::new();
                        if i < 2 {
                            yield Ok::<Event, Infallible>(sse_event("status", json!({"phase":"reading","message": format!("Reading README: {}", repo.full_name), "url": format!("https://github.com/{}", repo.full_name), "id": id})));
                            if let Ok(readme) = tools::fetch_github_readme(&client, &repo.full_name).await { extract = tools::pick_relevant_extract(&readme, &q, 1600); }
                        }
                        if extract.is_empty() { extract = repo.description.clone().unwrap_or_default(); }
                        let snippet = format!("⭐ {} · {} · {}", repo.stars, repo.language.clone().unwrap_or_else(|| "n/a".into()), repo.description.clone().unwrap_or_else(|| "no description".into()));
                        let src = tools::EvidenceSource { id, title: format!("{} ({}★)", repo.full_name, repo.stars), url: repo.html_url.clone(), domain: "github.com".into(), snippet, extract, kind: "github".into() };
                        yield Ok::<Event, Infallible>(sse_event("source", json!(src))); sources.push(src);
                    }
                    let header = format!("GITHUB RESEARCH (repos + README) for: {}", q);
                    let context = tools::build_context(&header, &sources, &format!("Reviewed {} repository(ies).", sources.len()));
                    yield Ok::<Event, Infallible>(sse_event("done", json!(tools::ToolResponse { ok: true, tool: "github".into(), query: q, context, items, sources, error: None })));
                }
                Err(e) => { yield Ok::<Event, Infallible>(sse_event("error", json!({"message": format!("GitHub search error: {}", e)}))); }
            }
        } else if kind == "url" {
            let target = if q.starts_with("http://") || q.starts_with("https://") { q.clone() } else { format!("https://{}", q) };
            yield Ok::<Event, Infallible>(sse_event("status", json!({"phase":"reading","message": format!("Reading page: {}", target), "url": target})));
            let res = tools::tool_url(&client, &target).await;
            for s in &res.sources { yield Ok::<Event, Infallible>(sse_event("source", json!(s))); }
            yield Ok::<Event, Infallible>(sse_event("done", json!(res)));
        } else if kind == "arbol" {
            yield Ok::<Event, Infallible>(sse_event("status", json!({"phase":"search","message": format!("Searching local library: {}", q), "path": library_path})));
            let res = tools::tool_arbol(&library_path, &q).await;
            for s in &res.sources { yield Ok::<Event, Infallible>(sse_event("source", json!(s))); }
            yield Ok::<Event, Infallible>(sse_event("done", json!(res)));
        } else if kind == "wikipedia" {
            yield Ok::<Event, Infallible>(sse_event("status", json!({"phase":"search","message": format!("Searching Wikipedia: {}", q), "url": format!("https://es.wikipedia.org/w/index.php?search={}", urlencoding::encode(&q))})));
            let res = tools::tool_wikipedia(&client, &q).await;
            yield Ok::<Event, Infallible>(sse_event("results", json!({"tool":"wikipedia","query": q, "items": res.items})));
            for s in &res.sources { yield Ok::<Event, Infallible>(sse_event("source", json!(s))); }
            yield Ok::<Event, Infallible>(sse_event("done", json!(res)));
        } else if kind == "arxiv" {
            yield Ok::<Event, Infallible>(sse_event("status", json!({"phase":"search","message": format!("Searching arXiv: {}", q), "url": format!("https://arxiv.org/search/?query={}&searchtype=all", urlencoding::encode(&q))})));
            let res = tools::tool_arxiv(&client, &q).await;
            yield Ok::<Event, Infallible>(sse_event("results", json!({"tool":"arxiv","query": q, "items": res.items})));
            for s in &res.sources { yield Ok::<Event, Infallible>(sse_event("source", json!(s))); }
            yield Ok::<Event, Infallible>(sse_event("done", json!(res)));
        } else if kind == "docs" {
            yield Ok::<Event, Infallible>(sse_event("status", json!({"phase":"search","message": format!("Searching documentation: {}", q), "url": format!("https://html.duckduckgo.com/html/?q={}", urlencoding::encode(&format!("docs {}", q)))})));
            let res = tools::tool_docs(&client, &q).await;
            yield Ok::<Event, Infallible>(sse_event("results", json!({"tool":"docs","query": q, "items": res.items})));
            for s in &res.sources { yield Ok::<Event, Infallible>(sse_event("source", json!(s))); }
            yield Ok::<Event, Infallible>(sse_event("done", json!(res)));
        } else if kind == "multi" {
            let sources = if multi_sources_cfg.is_empty() { vec!["web".into(),"wikipedia".into(),"github".into()] } else { multi_sources_cfg.clone() };
            yield Ok::<Event, Infallible>(sse_event("status", json!({"phase":"search","message": format!("Searching {} sources in parallel: {}", sources.join(", "), q), "url": ""})));
            let res = tools::tool_multi(&client, &library_path, &q, &sources).await;
            yield Ok::<Event, Infallible>(sse_event("results", json!({"tool":"multi","query": q, "items": res.items})));
            for source in &res.sources {
                yield Ok::<Event, Infallible>(sse_event("source", json!(source)));
            }
            yield Ok::<Event, Infallible>(sse_event("done", json!(res)));
        } else {
            yield Ok::<Event, Infallible>(sse_event("error", json!({"message": format!("Unknown investigation type: {}", kind)})));
        }
    };

    Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(15))
                .text("ping"),
        )
        .into_response()
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CmdPlanReq {
    pub command: String,
}

#[utoipa::path(post, path = "/api/tools/cmd/plan", tag = "tools", request_body = CmdPlanReq, responses((status = 200, description = "Command plan; execution is not performed", body = CommandPlanSchema)))]
pub async fn tool_cmd_plan(Json(payload): Json<CmdPlanReq>) -> impl IntoResponse {
    Json(tools::plan_cmd(&payload.command))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CmdExecReq {
    pub command: String,
    /// Optional conversation id; when omitted, falls back to the active conversation.
    #[serde(default)]
    pub conversation_id: Option<String>,
}

#[utoipa::path(post, path = "/api/tools/cmd/exec", tag = "tools", request_body = CmdExecReq, responses((status = 200, description = "Command execution result", body = CommandExecutionSchema), (status = 400, description = "Conversation or workspace validation failed", body = ApiErrorResponse)))]
pub async fn tool_cmd_exec(
    State(state): State<AppState>,
    Json(payload): Json<CmdExecReq>,
) -> impl IntoResponse {
    let cwd = {
        let st = state.storage.lock().await;
        let target = payload
            .conversation_id
            .clone()
            .or_else(|| st.active_conversation_id.clone());
        let Some(id) = target else {
            return (
                StatusCode::BAD_REQUEST,
                Json(ApiErrorResponse {
                    ok: false,
                    error: "No conversation selected".to_string(),
                }),
            )
                .into_response();
        };
        if !st
            .conversations
            .iter()
            .any(|conversation| conversation.id == id)
        {
            return (
                StatusCode::BAD_REQUEST,
                Json(ApiErrorResponse {
                    ok: false,
                    error: "Unknown conversation".to_string(),
                }),
            )
                .into_response();
        }
        let Some(dir) = storage::Storage::existing_workspace_dir(&id) else {
            return (
                StatusCode::BAD_REQUEST,
                Json(ApiErrorResponse {
                    ok: false,
                    error: "Create a workspace with /create before running commands.".to_string(),
                }),
            )
                .into_response();
        };
        dir
    };
    let res = tools::exec_cmd(&payload.command, Some(&cwd)).await;
    Json(res).into_response()
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct WorkspaceListReq {
    pub conversation_id: String,
    #[serde(default)]
    pub path: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct WorkspaceReadReq {
    pub conversation_id: String,
    pub path: String,
}

async fn workspace_root(
    state: &AppState,
    conversation_id: &str,
) -> Result<std::path::PathBuf, Response> {
    let st = state.storage.lock().await;
    if !st
        .conversations
        .iter()
        .any(|conversation| conversation.id == conversation_id)
    {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiErrorResponse {
                ok: false,
                error: "Unknown conversation".to_string(),
            }),
        )
            .into_response());
    }
    storage::Storage::existing_workspace_dir(conversation_id).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(ApiErrorResponse {
                ok: false,
                error: "Workspace not found".to_string(),
            }),
        )
            .into_response()
    })
}

#[utoipa::path(post, path = "/api/workspace/list", tag = "workspace", request_body = WorkspaceListReq, responses((status = 200, description = "Workspace file paths", body = WorkspaceListResponse), (status = 400, description = "Invalid workspace request", body = ApiErrorResponse), (status = 404, description = "Workspace not found", body = ApiErrorResponse)))]
pub async fn workspace_list(
    State(state): State<AppState>,
    Json(payload): Json<WorkspaceListReq>,
) -> Response {
    let root = match workspace_root(&state, &payload.conversation_id).await {
        Ok(root) => root,
        Err(response) => return response,
    };
    match tools::workspace_list(&root, &payload.path) {
        Ok(files) => Json(WorkspaceListResponse {
            ok: true,
            files: Some(files),
            error: None,
        })
        .into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(WorkspaceListResponse {
                ok: false,
                files: None,
                error: Some(error.to_string()),
            }),
        )
            .into_response(),
    }
}

#[utoipa::path(post, path = "/api/workspace/read", tag = "workspace", request_body = WorkspaceReadReq, responses((status = 200, description = "Workspace file contents", body = WorkspaceReadResponse), (status = 400, description = "Invalid workspace request", body = ApiErrorResponse), (status = 404, description = "Workspace not found", body = ApiErrorResponse)))]
pub async fn workspace_read(
    State(state): State<AppState>,
    Json(payload): Json<WorkspaceReadReq>,
) -> Response {
    let root = match workspace_root(&state, &payload.conversation_id).await {
        Ok(root) => root,
        Err(response) => return response,
    };
    match tools::workspace_read(&root, &payload.path) {
        Ok(content) => Json(WorkspaceReadResponse {
            ok: true,
            path: Some(payload.path),
            content: Some(content),
            error: None,
        })
        .into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(WorkspaceReadResponse {
                ok: false,
                path: None,
                content: None,
                error: Some(error.to_string()),
            }),
        )
            .into_response(),
    }
}

// ---------- History endpoints ----------

#[utoipa::path(get, path = "/api/history", tag = "history", responses((status = 200, description = "Conversation summaries", body = HistoryListResponse)))]
pub async fn list_history(State(state): State<AppState>) -> impl IntoResponse {
    let st = state.storage.lock().await;
    let mut items: Vec<HistorySummary> = st
        .conversations
        .iter()
        .map(|conversation| HistorySummary {
            id: conversation.id.clone(),
            title: conversation.title.clone(),
            title_custom: conversation.title_custom,
            created_at: conversation.created_at,
            updated_at: conversation.updated_at,
            message_count: conversation.messages.len(),
        })
        .collect();
    items.sort_by_key(|item| std::cmp::Reverse(item.updated_at));
    Json(HistoryListResponse {
        ok: true,
        active_conversation_id: st.active_conversation_id.clone(),
        items,
    })
}

#[utoipa::path(get, path = "/api/history/{id}", tag = "history", params(("id" = String, Path, description = "Conversation ID")), responses((status = 200, description = "Conversation details", body = ConversationResponse), (status = 404, description = "Conversation not found", body = ApiErrorResponse)))]
pub async fn get_history(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let st = state.storage.lock().await;
    match st.get_conversation(&id) {
        Some(conversation) => Json(ConversationResponse {
            ok: true,
            conversation,
        })
        .into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(ApiErrorResponse {
                ok: false,
                error: "Conversation not found".to_string(),
            }),
        )
            .into_response(),
    }
}

#[utoipa::path(delete, path = "/api/history/{id}", tag = "history", params(("id" = String, Path, description = "Conversation ID")), responses((status = 200, description = "Deletion outcome", body = DeleteHistoryResponse)))]
pub async fn delete_history(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let mut st = state.storage.lock().await;
    let removed = st.delete_conversation(&id);
    // Logs are split by chat; remove the logs of the deleted chat.
    {
        let mut logs = state.logs.lock().await;
        logs.retain(|l| {
            l.get("chat_id")
                .and_then(|c| c.as_str())
                .map(|c| c != id)
                .unwrap_or(true)
        });
    }
    let _ = st.save();
    Json(DeleteHistoryResponse {
        ok: removed,
        active_conversation_id: st.active_conversation_id.clone(),
    })
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SaveHistoryReq {
    pub conversation: Conversation,
}

#[utoipa::path(post, path = "/api/history", tag = "history", request_body = SaveHistoryReq, responses((status = 200, description = "Conversation saved", body = SimpleOkResponse)))]
pub async fn save_history(
    State(state): State<AppState>,
    Json(payload): Json<SaveHistoryReq>,
) -> impl IntoResponse {
    let mut st = state.storage.lock().await;
    st.upsert_conversation(payload.conversation);
    let _ = st.save();
    Json(SimpleOkResponse { ok: true })
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RenameHistoryReq {
    pub title: String,
}

#[utoipa::path(post, path = "/api/history/{id}/title", tag = "history", params(("id" = String, Path, description = "Conversation ID")), request_body = RenameHistoryReq, responses((status = 200, description = "Conversation title updated", body = RenameHistoryResponse), (status = 400, description = "Title is empty", body = ApiErrorResponse), (status = 404, description = "Conversation not found", body = ApiErrorResponse), (status = 500, description = "Conversation could not be saved", body = ApiErrorResponse)))]
pub async fn rename_history(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<RenameHistoryReq>,
) -> Response {
    let title: String = payload
        .title
        .trim()
        .chars()
        .filter(|character| !character.is_control())
        .take(80)
        .collect();
    if title.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(RenameHistoryResponse {
                ok: false,
                title: None,
                error: Some("Title must not be empty".to_string()),
            }),
        )
            .into_response();
    }

    let mut st = state.storage.lock().await;
    let Some(conversation) = st
        .conversations
        .iter_mut()
        .find(|conversation| conversation.id == id)
    else {
        return (
            StatusCode::NOT_FOUND,
            Json(ApiErrorResponse {
                ok: false,
                error: "Conversation not found".to_string(),
            }),
        )
            .into_response();
    };
    conversation.title = title.clone();
    conversation.title_custom = true;
    if let Err(error) = st.save() {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiErrorResponse {
                ok: false,
                error: error.to_string(),
            }),
        )
            .into_response();
    }
    Json(RenameHistoryResponse {
        ok: true,
        title: Some(title),
        error: None,
    })
    .into_response()
}

#[utoipa::path(post, path = "/api/new_chat", tag = "history", responses((status = 200, description = "New conversation", body = NewChatResponse)))]
pub async fn new_chat(State(state): State<AppState>) -> impl IntoResponse {
    let mut st = state.storage.lock().await;
    let conv = st.new_conversation();
    let _ = st.save();
    Json(NewChatResponse {
        ok: true,
        conversation: conv,
    })
}

// ---------- Chat / local AI proxy ----------

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChatRequest {
    pub messages: Vec<ClientMessage>,
    #[serde(default)]
    pub think: bool,
    /// Optional: when true, allow server-side tool calling loop (default true)
    #[serde(default = "default_true")]
    pub auto_tools: bool,
    /// Optional conversation id to associate/save
    #[serde(default)]
    pub conversation_id: Option<String>,
    /// Optional search mode override (auto/web/github/wikipedia/arxiv/docs/arbol/multi)
    #[serde(default)]
    pub search_mode: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct ClientMessage {
    pub role: String,
    pub content: String,
    #[serde(default)]
    pub reasoning: Option<String>,
}

fn sse_event(name: &str, data: Value) -> Event {
    Event::default().event(name).data(data.to_string())
}

#[utoipa::path(post, path = "/api/chat", tag = "chat", request_body = ChatRequest, responses((status = 200, description = "SSE events: status, meta, tool, delta, reasoning, usage, done, error", content_type = "text/event-stream", body = String), (status = 400, description = "Unknown conversation ID", body = ApiErrorResponse)))]
pub async fn chat(State(state): State<AppState>, Json(payload): Json<ChatRequest>) -> Response {
    // Prepare config snapshot. NEVER fall back to the active conversation for an explicit
    // chat request: each chat must stay isolated from the others.
    let (config, conv_id) = {
        let st = state.storage.lock().await;
        let conv_id = payload
            .conversation_id
            .clone()
            .filter(|id| st.conversations.iter().any(|c| &c.id == id));
        (st.config.clone(), conv_id)
    };

    if payload.conversation_id.is_some() && conv_id.is_none() {
        return (
            StatusCode::BAD_REQUEST,
            Json(ApiErrorResponse {
                ok: false,
                error: "Unknown conversation_id".to_string(),
            }),
        )
            .into_response();
    }

    let api_url = config.api_url.trim_end_matches('/').to_string();
    let system_prompt = config.active_prompt();
    let search_mode = payload
        .search_mode
        .clone()
        .unwrap_or_else(|| config.search_mode.clone());
    // Reasoning mode: "on" forces thinking on, "off" forces it off, "auto" uses the client flag.
    let think = match config.reasoning_mode.trim() {
        "on" => true,
        "off" => false,
        _ => payload.think,
    };

    push_log(&state, json!({"ts": now_ts(), "kind":"chat_request", "chat_id": conv_id.clone().unwrap_or_default(), "api_url": api_url, "think": think, "auto_tools": payload.auto_tools, "search_mode": search_mode.clone(), "messages": payload.messages.len(), "last_user": payload.messages.iter().rev().find(|m| m.role=="user").map(|m| trim_to_chars(&m.content, 800)).unwrap_or_default()})).await;

    // Build messages for the local AI model (OpenAI format). Keep same system prefix for cache.
    let mut model_messages: Vec<Value> = Vec::new();
    model_messages.push(json!({"role": "system", "content": system_prompt}));
    model_messages.push(json!({"role": "system", "content": "Tool use guidance: choose only tools relevant to the user's goal. Use docs_search for technical/API documentation, github_search for repositories and project examples, arxiv_search for academic papers, web_search for current/general information, wikipedia_search for background, search_arbol for the user's local library, and multi_search for questions that benefit from independent sources. Cite research claims with the returned [S#] IDs. For coding tasks, use workspace_list/workspace_read before editing and workspace_write only inside the active chat workspace. Never claim files changed unless a write tool succeeded. When reporting workspace paths, quote the exact path returned by the tool and identify it as relative to the workspace; do not prepend a slash. Do not execute shell commands; use propose_cmd and wait for explicit user confirmation."}));

    // Apply slash-command tool augmentation on the latest user message.
    let mut messages = payload.messages.clone();
    let mut tool_context_note: Option<String> = None;
    if let Some(last) = messages.iter().rev().find(|m| m.role == "user").cloned() {
        let trimmed = last.content.trim();
        if let Some(tool_res) =
            maybe_run_slash_tool(&state, &config.library_path, trimmed, conv_id.as_deref()).await
        {
            let ctx = if tool_res.context.trim().is_empty() {
                tool_res
                    .error
                    .clone()
                    .unwrap_or_else(|| "(no result)".into())
            } else {
                tool_res.context.clone()
            };
            if let Some(last_mut) = messages.iter_mut().rev().find(|m| m.role == "user") {
                let instructions = if tool_res.tool == "create" && tool_res.ok {
                    "The user invoked /create. This creates an empty workspace for the current chat; no project files have been created yet. Confirm the workspace path from the context and ask what they want to build. Do not say that evidence is missing."
                } else if tool_res.tool == "create" {
                    "The user invoked /create, but workspace creation failed. Clearly report the error from the context; do not claim a workspace was created."
                } else {
                    "Answer using ONLY the context above when relevant. Cite sources as [S1], [S2]. If evidence is missing, reply exactly: \"Not found in reviewed sources\" and explain what was missing. Do not invent links."
                };
                let enriched = format!(
                    "{}\n\n[TOOL CONTEXT]\n{}\n\n[INSTRUCTIONS]\n{}",
                    trimmed,
                    trim_to_chars(&ctx, MAX_CONTEXT_CHARS),
                    instructions
                );
                last_mut.content = enriched;
                tool_context_note = Some(if tool_res.tool == "create" && tool_res.ok {
                    format!("Workspace ready: {}", tool_res.context)
                } else if tool_res.tool == "create" {
                    format!(
                        "Could not create workspace: {}",
                        tool_res.error.as_deref().unwrap_or("unknown error")
                    )
                } else {
                    format!(
                        "Tool /{} executed ({} source(s)).",
                        tool_res.tool,
                        tool_res.sources.len()
                    )
                });
            }
        } else if trimmed.starts_with("/cmd ") {
            let cmd = trimmed.strip_prefix("/cmd ").unwrap_or("").trim();
            let plan = tools::plan_cmd(cmd);
            let msg = format!(
                "Proposed command: `{}`\n\nRun this command only if the user confirms it from the UI. Do not run it on your own.",
                plan.command
            );
            let stream = async_stream::stream! {
                yield Ok::<Event, Infallible>(sse_event("tool", json!({"tool":"cmd","plan": plan})));
                yield Ok::<Event, Infallible>(sse_event("delta", json!({"content": msg})));
                yield Ok::<Event, Infallible>(sse_event("done", json!({"ok": true, "reason":"cmd_plan"})));
            };
            return Sse::new(stream)
                .keep_alive(KeepAlive::default())
                .into_response();
        }
    }

    // Limit total context size roughly by trimming older messages content (keep system + last 12 messages)
    let max_msgs = 16usize;
    let start = messages.len().saturating_sub(max_msgs);
    for m in messages.iter().skip(start) {
        let role = match m.role.as_str() {
            "assistant" | "user" | "system" => m.role.as_str(),
            _ => "user",
        };
        let content = trim_to_chars(&m.content, MAX_CONTEXT_CHARS);
        model_messages.push(json!({"role": role, "content": content}));
    }

    // Acquire the model lock (strict queue). We hold it for the duration of the streaming response.
    let permit = state.model_lock.clone().lock_owned().await;

    // Spawned stream that performs the request and forwards SSE.
    let client = state.client.clone();
    let auto_tools = payload.auto_tools;

    let stream = async_stream::stream! {
        yield Ok::<Event, Infallible>(sse_event("status", json!({"phase":"thinking","message":"Thinking / queued for the local AI..."})));
        if let Some(note) = tool_context_note {
            yield Ok::<Event, Infallible>(sse_event("meta", json!({"note": note})));
        }
        // Hold permit until stream ends
        let _permit = permit;
        yield Ok::<Event, Infallible>(sse_event("status", json!({"phase":"thinking","message":"Generating response (local AI)..."})));

        // Tool-calling loop (non-stream detection) then final stream.
        let mut working_messages = model_messages.clone();
        let mut tool_round = 0usize;
        let max_tool_rounds = 2usize;

        // log outgoing payload summary
        push_log(&state, json!({"ts": now_ts(), "kind":"model_request", "chat_id": conv_id.clone().unwrap_or_default(), "url": format!("{}/chat/completions", api_url), "think": think, "auto_tools": auto_tools, "messages": working_messages.iter().map(|m| json!({"role": m.get("role"), "content_preview": m.get("content").and_then(|c| c.as_str()).map(|t| trim_to_chars(t, 400)).unwrap_or_default()})).collect::<Vec<_>>()})).await;

        if auto_tools {
            let mode_tools = tool_definitions_for_mode(&search_mode);
            loop {
                if tool_round >= max_tool_rounds { break; }
                yield Ok::<Event, Infallible>(sse_event("status", json!({"phase":"thinking","message": if tool_round == 0 { "Thinking..." } else { "Analyzing tool results..." }})));
                match request_model_once(&client, &api_url, &working_messages, think, false, Some(&mode_tools)).await {
                    Ok(OneShot::ToolCalls { tool_calls, assistant_content, reasoning }) => {
                        tool_round += 1;
                        // Filter tool calls according to the active search mode.
                        let allowed = allowed_tool_names(&search_mode);
                        let tool_calls: Vec<Value> = tool_calls
                            .into_iter()
                            .filter(|tc| {
                                let name = tc.get("function").and_then(|f| f.get("name")).and_then(|v| v.as_str()).unwrap_or("");
                                allowed.contains(&name)
                                    || matches!(name, "workspace_list" | "workspace_read" | "workspace_write")
                                    || name.is_empty()
                            })
                            .collect();
                        if tool_calls.is_empty() {
                            // The search mode excludes every requested tool; go to the final stream.
                            break;
                        }
                        // append assistant tool call message
                        working_messages.push(json!({
                            "role": "assistant",
                            "content": assistant_content.unwrap_or_default(),
                            "tool_calls": tool_calls,
                        }));
                        // execute tools
                        for tc in tool_calls.iter() {
                            let name = tc.get("function").and_then(|f| f.get("name")).and_then(|v| v.as_str()).unwrap_or("");
                            let args_str = tc.get("function").and_then(|f| f.get("arguments")).and_then(|v| v.as_str()).unwrap_or("{}");
                            let args: Value = serde_json::from_str(args_str).unwrap_or(json!({}));
                            let id = tc.get("id").and_then(|v| v.as_str()).unwrap_or("");
                            let query_hint = args.get("query").and_then(|v| v.as_str()).or_else(|| args.get("url").and_then(|v| v.as_str())).unwrap_or("");
                            let url_hint = if name == "web_search" { format!("https://html.duckduckgo.com/html/?q={}", urlencoding::encode(query_hint)) }
                                else if name == "github_search" { format!("https://github.com/search?q={}&type=repositories", urlencoding::encode(query_hint)) }
                                else if name == "read_url" { query_hint.to_string() }
                                else { String::new() };
                            yield Ok::<Event, Infallible>(sse_event("tool", json!({"name": name, "status":"running", "query": query_hint, "url": url_hint})));
                            let workspace = conv_id
                                .as_deref()
                                .and_then(storage::Storage::existing_workspace_dir);
                            let tool_result = execute_tool_call(&client, &config.library_path, workspace.as_deref(), name, &args).await;
                            if name == "propose_cmd" {
                                if let Some(plan) = tool_result.get("plan") {
                                    yield Ok::<Event, Infallible>(sse_event("tool", json!({"tool":"cmd", "plan": plan})));
                                }
                            }
                            // emit sources for UI
                            if let Some(sources) = tool_result.get("sources") {
                                yield Ok::<Event, Infallible>(sse_event("meta", json!({"note": format!("{} completed", name), "sources": sources})));
                            }
                            let result_note = if let Some(files) = tool_result.get("files").and_then(Value::as_array) {
                                format!("{} file(s) in workspace", files.len())
                            } else if let Some(path) = tool_result.get("path").and_then(Value::as_str) {
                                format!("{} {}", name, path)
                            } else if let Some(error) = tool_result.get("error").and_then(Value::as_str) {
                                format!("{}: {}", name, error)
                            } else {
                                format!("{} completed", name)
                            };
                            let content = serde_json::to_string(&tool_result).unwrap_or_else(|_| "{\"error\":\"serialization\"}".into());
                            working_messages.push(json!({
                                "role": "tool",
                                "tool_call_id": id,
                                "name": name,
                                "content": trim_to_chars(&content, MAX_CONTEXT_CHARS),
                            }));
                            yield Ok::<Event, Infallible>(sse_event("tool", json!({"name": name, "status":"done", "result": result_note})));
                        }
                        // Emit reasoning (if any) from the tool-call assistant message.
                        if let Some(r) = reasoning {
                            if !r.is_empty() {
                                yield Ok::<Event, Infallible>(sse_event("reasoning", json!({"content": r})));
                            }
                        }
                        // continue loop to allow another round or final
                        continue;
                    }
                    Ok(OneShot::Final { content, reasoning, usage }) => {
                        // Model answered directly without tool calls; stream it as a single delta for simplicity.
                        if let Some(r) = reasoning {
                            if !r.is_empty() {
                                yield Ok::<Event, Infallible>(sse_event("reasoning", json!({"content": r})));
                            }
                        }
                        if !content.is_empty() {
                            yield Ok::<Event, Infallible>(sse_event("delta", json!({"content": content})));
                        }
                        yield Ok::<Event, Infallible>(sse_event("done", json!({"ok": true, "usage": usage})));
                        return;
                    }
                    Ok(OneShot::NoToolSupport) => {
                        // fall back to streaming directly
                        break;
                    }
                    Err(e) => {
                        // if the non-stream probe failed, fall back to streaming attempt
                        yield Ok::<Event, Infallible>(sse_event("meta", json!({"warning": format!("Tool-calling probe failed, falling back to direct stream: {}", e)})));
                        break;
                    }
                }
            }
        }

        // Final streaming request
        let body = build_chat_body(&working_messages, think, true, None);
        let endpoint = format!("{}/chat/completions", api_url.trim_end_matches('/'));
        let resp = match client.post(&endpoint).json(&body).send().await {
            Ok(r) => r,
            Err(e) => {
                yield Ok::<Event, Infallible>(sse_event("error", json!({"message": format!("Could not connect to the local AI server: {}", e)})));
                return;
            }
        };
        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            yield Ok::<Event, Infallible>(sse_event("error", json!({"message": format!("Local AI error ({}): {}", status, trim_to_chars(&text, 1000))})));
            return;
        }

        let mut stream = resp.bytes_stream();
        let mut buffer = String::new();
        let mut full = String::new();
        let mut full_reasoning = String::new();
        let mut finish_reason: Option<String> = None;
        while let Some(chunk) = stream.next().await {
            match chunk {
                Ok(bytes) => {
                    let part = String::from_utf8_lossy(&bytes);
                    buffer.push_str(&part);
                    while let Some(pos) = buffer.find('\n') {
                        let mut line = buffer[..pos].to_string();
                        buffer = buffer[pos + 1..].to_string();
                        if line.ends_with('\r') { line.pop(); }
                        let line = line.trim();
                        if line.is_empty() { continue; }
                        if !line.starts_with("data:") { continue; }
                        let data = line.trim_start_matches("data:").trim();
                        if data == "[DONE]" {
                            yield Ok::<Event, Infallible>(sse_event("done", json!({"ok": true, "finish_reason": finish_reason})));
                            return;
                        }
                        if let Ok(v) = serde_json::from_str::<Value>(data) {
                            // OpenAI-style delta
                            if let Some(choices) = v.get("choices").and_then(|c| c.as_array()) {
                                if let Some(choice) = choices.first() {
                                    if let Some(fr) = choice.get("finish_reason").and_then(|x| x.as_str()) {
                                        finish_reason = Some(fr.to_string());
                                    }
                                    let delta = choice.get("delta").cloned().unwrap_or_else(|| choice.get("message").cloned().unwrap_or(Value::Null));
                                    if let Some(reasoning) = delta.get("reasoning_content").and_then(|x| x.as_str()) {
                                        if !reasoning.is_empty() {
                                            full_reasoning.push_str(reasoning);
                                            yield Ok::<Event, Infallible>(sse_event("reasoning", json!({"content": reasoning})));
                                        }
                                    }
                                    // some models use "reasoning"
                                    if let Some(reasoning) = delta.get("reasoning").and_then(|x| x.as_str()) {
                                        if !reasoning.is_empty() {
                                            full_reasoning.push_str(reasoning);
                                            yield Ok::<Event, Infallible>(sse_event("reasoning", json!({"content": reasoning})));
                                        }
                                    }
                                    if let Some(content) = delta.get("content").and_then(|x| x.as_str()) {
                                        if !content.is_empty() {
                                            full.push_str(content);
                                            yield Ok::<Event, Infallible>(sse_event("delta", json!({"content": content})));
                                        }
                                    }
                                    // tool calls in stream (best effort)
                                    if let Some(tcs) = delta.get("tool_calls") {
                                        yield Ok::<Event, Infallible>(sse_event("tool_calls_delta", json!({"tool_calls": tcs})));
                                    }
                                }
                            }
                            // usage
                            if let Some(usage) = v.get("usage") {
                                yield Ok::<Event, Infallible>(sse_event("usage", json!({"usage": usage})));
                            }
                        }
                    }
                }
                Err(e) => {
                    yield Ok::<Event, Infallible>(sse_event("error", json!({"message": format!("Stream interrupted: {}", e)})));
                    return;
                }
            }
        }
        yield Ok::<Event, Infallible>(sse_event("done", json!({"ok": true, "finish_reason": finish_reason})));
    };

    Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(15))
                .text("ping"),
        )
        .into_response()
}

fn build_chat_body(
    messages: &[Value],
    think: bool,
    stream: bool,
    tools: Option<&[Value]>,
) -> Value {
    let mut body = json!({
        "messages": messages,
        "stream": stream,
        "temperature": 0.2,
        "chat_template_kwargs": {"enable_thinking": think}
    });
    if stream {
        body["stream_options"] = json!({"include_usage": true});
    }
    if let Some(tools) = tools {
        body["tools"] = json!(tools);
        body["tool_choice"] = json!("auto");
        body["parallel_tool_calls"] = json!(false);
    }
    body
}

fn allowed_tool_names(search_mode: &str) -> Vec<&'static str> {
    let mut names = match search_mode {
        "web" => vec!["web_search", "read_url", "propose_cmd"],
        "github" => vec!["github_search", "propose_cmd"],
        "wikipedia" => vec!["wikipedia_search", "propose_cmd"],
        "arxiv" => vec!["arxiv_search", "propose_cmd"],
        "docs" => vec!["docs_search", "propose_cmd"],
        "arbol" => vec!["search_arbol", "propose_cmd"],
        "multi" => vec!["multi_search", "propose_cmd"],
        _ => vec![
            "web_search",
            "github_search",
            "wikipedia_search",
            "arxiv_search",
            "docs_search",
            "read_url",
            "search_arbol",
            "multi_search",
            "propose_cmd",
        ],
    };
    names.extend(["workspace_list", "workspace_read", "workspace_write"]);
    names
}

fn tool_definitions_for_mode(search_mode: &str) -> Vec<Value> {
    let allowed = allowed_tool_names(search_mode);
    tool_definitions()
        .into_iter()
        .filter(|definition| {
            definition
                .get("function")
                .and_then(|function| function.get("name"))
                .and_then(Value::as_str)
                .is_some_and(|name| allowed.contains(&name))
        })
        .collect()
}

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({"type":"function","function":{"name":"web_search","description":"Search current/general web information, then read top pages. Use for recent facts or broad topics. Returns evidence with [S#] citations.","parameters":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}}}),
        json!({"type":"function","function":{"name":"github_search","description":"Find public GitHub repositories and inspect their READMEs. Use for open-source projects, libraries, and implementation examples; not for general web research.","parameters":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}}}),
        json!({"type":"function","function":{"name":"wikipedia_search","description":"Search Wikipedia (ES/EN) and return extracts with evidence [S#].","parameters":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}}}),
        json!({"type":"function","function":{"name":"arxiv_search","description":"Search academic and scientific papers on arXiv. Use for research literature and papers, not ordinary how-to questions.","parameters":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}}}),
        json!({"type":"function","function":{"name":"docs_search","description":"Search official technical documentation and read relevant pages. Prefer this for APIs, languages, frameworks, and version-specific usage.","parameters":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}}}),
        json!({"type":"function","function":{"name":"read_url","description":"Read a URL and return clean content as evidence [S1].","parameters":{"type":"object","properties":{"url":{"type":"string"}},"required":["url"]}}}),
        json!({"type":"function","function":{"name":"search_arbol","description":"Search the local library (.md/.txt) and return evidence [S#].","parameters":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}}}),
        json!({"type":"function","function":{"name":"multi_search","description":"Search multiple sources (web/wikipedia/github/docs/arxiv) and combine evidence [S#]. Use it to investigate deeply.","parameters":{"type":"object","properties":{"query":{"type":"string"},"sources":{"type":"array","items":{"type":"string"}}},"required":["query"]}}}),
        json!({"type":"function","function":{"name":"workspace_list","description":"List files in the active conversation's workspace. Use before reading or editing project files. Paths are relative to the workspace root.","parameters":{"type":"object","properties":{"path":{"type":"string","description":"Optional relative directory path; omit for workspace root"}}}}}),
        json!({"type":"function","function":{"name":"workspace_read","description":"Read a UTF-8 file from the active conversation's workspace (maximum 1 MB). Path must be relative to the workspace root.","parameters":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}}}),
        json!({"type":"function","function":{"name":"workspace_write","description":"Create or replace a UTF-8 file inside the active conversation's workspace (maximum 1 MB). Use only after inspecting relevant files and explaining intended changes. Path must be relative to the workspace root.","parameters":{"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"}},"required":["path","content"]}}}),
        json!({"type":"function","function":{"name":"propose_cmd","description":"Propose a local command plan. The command is not executed until the user confirms it in the UI.","parameters":{"type":"object","properties":{"command":{"type":"string"}},"required":["command"]}}}),
    ]
}

enum OneShot {
    ToolCalls {
        tool_calls: Vec<Value>,
        assistant_content: Option<String>,
        reasoning: Option<String>,
    },
    Final {
        content: String,
        reasoning: Option<String>,
        usage: Value,
    },
    NoToolSupport,
}

async fn request_model_once(
    client: &reqwest::Client,
    api_url: &str,
    messages: &[Value],
    think: bool,
    stream: bool,
    tools: Option<&[Value]>,
) -> Result<OneShot, String> {
    let endpoint = format!("{}/chat/completions", api_url.trim_end_matches('/'));
    let body = build_chat_body(messages, think, stream, tools);
    let resp = client
        .post(&endpoint)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        // If tools not supported, signal fallback
        let lower = text.to_lowercase();
        if tools.is_some()
            && (lower.contains("tool")
                || lower.contains("unknown")
                || lower.contains("not supported")
                || lower.contains("invalid"))
        {
            return Ok(OneShot::NoToolSupport);
        }
        return Err(format!("HTTP {}: {}", status, trim_to_chars(&text, 800)));
    }
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| format!("Invalid JSON: {e}. Body: {}", trim_to_chars(&text, 500)))?;
    let choice = v
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .cloned()
        .unwrap_or(Value::Null);
    let message = choice.get("message").cloned().unwrap_or(Value::Null);
    let tool_calls = message
        .get("tool_calls")
        .and_then(|tc| tc.as_array())
        .cloned()
        .unwrap_or_default();
    let content = message
        .get("content")
        .and_then(|c| c.as_str())
        .map(|s| s.to_string());
    let reasoning = message
        .get("reasoning_content")
        .and_then(|c| c.as_str())
        .map(|s| s.to_string())
        .or_else(|| {
            message
                .get("reasoning")
                .and_then(|c| c.as_str())
                .map(|s| s.to_string())
        });
    let usage = v.get("usage").cloned().unwrap_or(json!({}));
    if !tool_calls.is_empty() {
        return Ok(OneShot::ToolCalls {
            tool_calls,
            assistant_content: content,
            reasoning,
        });
    }
    Ok(OneShot::Final {
        content: content.unwrap_or_default(),
        reasoning,
        usage,
    })
}

async fn execute_tool_call(
    client: &reqwest::Client,
    library_path: &str,
    workspace: Option<&std::path::Path>,
    name: &str,
    args: &Value,
) -> Value {
    match name {
        "web_search" => json!(
            tools::tool_web(
                client,
                args.get("query").and_then(|v| v.as_str()).unwrap_or("")
            )
            .await
        ),
        "github_search" => json!(
            tools::tool_github(
                client,
                args.get("query").and_then(|v| v.as_str()).unwrap_or("")
            )
            .await
        ),
        "wikipedia_search" => json!(
            tools::tool_wikipedia(
                client,
                args.get("query").and_then(|v| v.as_str()).unwrap_or("")
            )
            .await
        ),
        "arxiv_search" => json!(
            tools::tool_arxiv(
                client,
                args.get("query").and_then(|v| v.as_str()).unwrap_or("")
            )
            .await
        ),
        "docs_search" => json!(
            tools::tool_docs(
                client,
                args.get("query").and_then(|v| v.as_str()).unwrap_or("")
            )
            .await
        ),
        "read_url" => json!(
            tools::tool_url(
                client,
                args.get("url").and_then(|v| v.as_str()).unwrap_or("")
            )
            .await
        ),
        "search_arbol" => json!(
            tools::tool_arbol(
                library_path,
                args.get("query").and_then(|v| v.as_str()).unwrap_or("")
            )
            .await
        ),
        "multi_search" => {
            let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let sources: Vec<String> = args
                .get("sources")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            json!(tools::tool_multi(client, library_path, q, &sources).await)
        }
        "propose_cmd" => {
            let command = args.get("command").and_then(|v| v.as_str()).unwrap_or("");
            json!({"ok": true, "tool":"propose_cmd", "plan": tools::plan_cmd(command), "note":"Proposed command; requires user confirmation in the UI."})
        }
        "workspace_list" => match workspace {
            Some(root) => match tools::workspace_list(
                root,
                args.get("path").and_then(Value::as_str).unwrap_or(""),
            ) {
                Ok(files) => json!({"ok": true, "tool":"workspace_list", "files": files}),
                Err(error) => {
                    json!({"ok": false, "tool":"workspace_list", "error": error.to_string()})
                }
            },
            None => {
                json!({"ok": false, "tool":"workspace_list", "error":"Create a workspace with /create first."})
            }
        },
        "workspace_read" => match workspace {
            Some(root) => match tools::workspace_read(
                root,
                args.get("path").and_then(Value::as_str).unwrap_or(""),
            ) {
                Ok(content) => {
                    json!({"ok": true, "tool":"workspace_read", "path": args.get("path"), "content": content})
                }
                Err(error) => {
                    json!({"ok": false, "tool":"workspace_read", "error": error.to_string()})
                }
            },
            None => {
                json!({"ok": false, "tool":"workspace_read", "error":"Create a workspace with /create first."})
            }
        },
        "workspace_write" => match workspace {
            Some(root) => {
                let path = args.get("path").and_then(Value::as_str).unwrap_or("");
                let content = args.get("content").and_then(Value::as_str).unwrap_or("");
                match tools::workspace_write(root, path, content) {
                    Ok(()) => {
                        json!({"ok": true, "tool":"workspace_write", "path": path, "bytes": content.len()})
                    }
                    Err(error) => {
                        json!({"ok": false, "tool":"workspace_write", "error": error.to_string()})
                    }
                }
            }
            None => {
                json!({"ok": false, "tool":"workspace_write", "error":"Create a workspace with /create first."})
            }
        },
        _ => json!({"ok": false, "error": format!("Unknown tool: {name}")}),
    }
}

async fn maybe_run_slash_tool(
    state: &AppState,
    library_path: &str,
    text: &str,
    conv_id: Option<&str>,
) -> Option<tools::ToolResponse> {
    let trimmed = text.trim();
    if trimmed.contains("[TOOL CONTEXT]") {
        return None;
    }
    if trimmed == "/create" || trimmed.starts_with("/create ") {
        // Create a workspace folder for the conversation that sent this message.
        let Some(conv_id) = conv_id else {
            return Some(tools::ToolResponse {
                ok: false,
                tool: "create".to_string(),
                query: String::new(),
                context: String::new(),
                items: vec![],
                sources: vec![],
                error: Some("No active conversation for /create".into()),
            });
        };
        let dir = match storage::Storage::create_workspace(conv_id) {
            Ok(dir) => dir,
            Err(error) => {
                return Some(tools::ToolResponse {
                    ok: false,
                    tool: "create".to_string(),
                    query: String::new(),
                    context: String::new(),
                    items: vec![],
                    sources: vec![],
                    error: Some(format!("Could not create workspace: {error}")),
                });
            }
        };
        return Some(tools::ToolResponse {
            ok: true,
            tool: "create".to_string(),
            query: String::new(),
            context: format!("Workspace folder created: {}", dir.display()),
            items: vec![],
            sources: vec![],
            error: None,
        });
    }
    let (cmd, q) = if let Some(q) = trimmed.strip_prefix("/web ") {
        ("web", q)
    } else if let Some(q) = trimmed.strip_prefix("/gh ") {
        ("github", q)
    } else if let Some(q) = trimmed.strip_prefix("/url ") {
        ("url", q)
    } else if let Some(q) = trimmed.strip_prefix("/arbol ") {
        ("arbol", q)
    } else if let Some(q) = trimmed.strip_prefix("/wiki ") {
        ("wikipedia", q)
    } else if let Some(q) = trimmed.strip_prefix("/arxiv ") {
        ("arxiv", q)
    } else if let Some(q) = trimmed.strip_prefix("/docs ") {
        ("docs", q)
    } else if let Some(q) = trimmed.strip_prefix("/multi ") {
        ("multi", q)
    } else {
        return None;
    };
    let q = q.trim();
    if q.is_empty() {
        return Some(tools::ToolResponse {
            ok: false,
            tool: cmd.into(),
            query: q.into(),
            context: format!("Error: usage /{} <query>", cmd),
            items: vec![],
            sources: vec![],
            error: Some("Empty query".into()),
        });
    }
    Some(match cmd {
        "web" => tools::tool_web(&state.client, q).await,
        "github" => tools::tool_github(&state.client, q).await,
        "url" => tools::tool_url(&state.client, q).await,
        "arbol" => tools::tool_arbol(library_path, q).await,
        "wikipedia" => tools::tool_wikipedia(&state.client, q).await,
        "arxiv" => tools::tool_arxiv(&state.client, q).await,
        "docs" => tools::tool_docs(&state.client, q).await,
        "multi" => {
            let sources = {
                let st = state.storage.lock().await;
                st.config.multi_sources.clone()
            };
            tools::tool_multi(&state.client, library_path, q, &sources).await
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use utoipa::OpenApi;

    #[test]
    fn openapi_documents_every_api_operation_and_sse_stream() {
        let spec = serde_json::to_value(ApiDoc::openapi()).unwrap();
        let paths = spec["paths"].as_object().unwrap();
        assert_eq!(paths.len(), 21);

        let methods = [
            "get", "post", "put", "delete", "patch", "options", "head", "trace",
        ];
        let operation_count = paths
            .values()
            .map(|path| {
                path.as_object()
                    .unwrap()
                    .iter()
                    .filter(|(method, operation)| {
                        methods.contains(&method.as_str()) && operation.get("operationId").is_some()
                    })
                    .count()
            })
            .sum::<usize>();
        assert_eq!(operation_count, 24);
        assert!(
            spec["paths"]["/api/chat"]["post"]["responses"]["200"]["content"]
                .get("text/event-stream")
                .is_some()
        );
        assert!(
            spec["paths"]["/api/investigate"]["post"]["responses"]["200"]["content"]
                .get("text/event-stream")
                .is_some()
        );
    }

    fn tool_names(tools: &[Value]) -> Vec<&str> {
        tools
            .iter()
            .filter_map(|tool| tool["function"]["name"].as_str())
            .collect()
    }

    #[test]
    fn configured_search_mode_limits_tools_sent_to_model() {
        let docs_definitions = tool_definitions_for_mode("docs");
        let docs = tool_names(&docs_definitions);
        assert!(docs.contains(&"docs_search"));
        assert!(!docs.contains(&"web_search"));
        assert!(docs.contains(&"propose_cmd"));
        assert!(docs.contains(&"workspace_read"));

        let web_definitions = tool_definitions_for_mode("web");
        let web = tool_names(&web_definitions);
        assert!(web.contains(&"web_search"));
        assert!(web.contains(&"read_url"));
        assert!(!web.contains(&"github_search"));
    }

    #[test]
    fn chat_body_includes_only_the_selected_tool_schemas() {
        let selected = vec![tool_definitions()
            .into_iter()
            .find(|tool| tool["function"]["name"] == "docs_search")
            .unwrap()];

        let body = build_chat_body(&[], false, false, Some(&selected));
        assert_eq!(body["tools"].as_array().unwrap().len(), 1);
        assert_eq!(body["tools"][0]["function"]["name"], "docs_search");
        assert!(build_chat_body(&[], false, false, None)
            .get("tools")
            .is_none());
    }
}
