# Architecture

This document describes how IChatty (executable name: `ichatty`; legacy data directory: `ps4-ai`) is structured and how requests flow through the system. The app works with any OpenAI-compatible local AI server and is not tied to a specific device or model.

## Overview

- **Frontend**: static HTML/CSS/JS served by the Rust backend (`static/`). No build step.
- **Backend**: one local Axum server (`src/`) that:
  - composes separate API and frontend routers on the same origin,
  - serves the embedded UI,
  - stores config/history locally,
  - proxies chat to a configurable OpenAI-compatible local AI endpoint,
  - runs research tools and produces evidence-tagged context (`[S#]`).
- **Model backend**: any OpenAI-compatible local AI endpoint supporting `POST /v1/chat/completions` (SSE streaming) and `GET /v1/models`.

## Modules

### `src/main.rs`, `src/app.rs`, and `src/frontend.rs`
- `main.rs` is the binary entry point; `app.rs` initializes tracing and application state, composes routers, binds the server, and opens the app window.
- The API, Swagger UI, and embedded frontend share one loopback listener; frontend API requests stay same-origin.
- `frontend.rs` embeds `static/` via `rust-embed` and serves the assets.
- `app.rs` holds shared `AppState`:
  - `client: reqwest::Client` (HTTP client, rustls, browser-like UA).
  - `model_lock: Arc<Mutex<()>>` (serializes access to the local AI server; strict queue).
  - `storage: Arc<Mutex<Storage>>` (config + conversations).
  - `logs: Arc<Mutex<Vec<Value>>>` (in-memory ring buffer, max 200).
- On startup: loads storage, binds `127.0.0.1:${LOCAL_AI_PORT:-3847}` (`PS4_AI_PORT` is the legacy fallback), prints the URL, and tries to open an app window (Chrome/Chromium/Brave) before falling back to `xdg-open`.

### `src/api.rs`
API router, OpenAPI/Swagger documentation, HTTP handlers, and the chat orchestration layer.

The generated OpenAPI document covers the HTTP API (including request/response schemas and SSE media types). It is served locally at `/api-docs/openapi.json`, with Swagger UI at `/swagger-ui`; these routes use the same loopback listener as the app. Swagger UI assets are embedded in the binary at build time and are not requested from a CDN at runtime.

Key responsibilities:
- **Config/health**: `get_config`, `set_config`, `health` (checks `GET <api_url>/models` with a short timeout; older configs using `ps4_url` still load).
- **Tool endpoints**: thin wrappers around `tools::*` (`/api/tools/web|url|arbol|github|wikipedia|arxiv|docs|multi`).
- **Command endpoints**: `/api/tools/cmd/plan` (returns a plan) and `/api/tools/cmd/exec` (requires a valid conversation workspace as cwd and explicit UI confirmation).
- **History**: list/get/save/delete conversations and `new_chat`.
- **Logs**: `GET /api/logs` (in-memory). Entries carry a `chat_id` and are split by chat in the UI; they are removed when their chat is deleted.
- **Investigation (SSE)**: `/api/investigate` streams progress (`status`, `results`, `source`, `source_error`, `done`, `error`).
- **Chat (SSE)**: `/api/chat` is the main entry point (see flow below).

Important helpers in `api.rs`:
- `build_chat_body(...)` - builds the OpenAI-style request (`messages`, `stream`, `temperature`, `chat_template_kwargs.enable_thinking`, and optionally `tools`).
- `tool_definitions()` - OpenAI tool schemas exposed to the model (research, workspace file operations, and command planning).
- `request_model_once(...)` - non-streaming probe used to detect tool calls or lack of tool support.
- `execute_tool_call(...)` - dispatches model tool calls to `tools.rs`.
- `maybe_run_slash_tool(...)` - detects `/web /gh /url /arbol /wiki /arxiv /docs /multi /create` prefixes and runs the tool server-side before calling the model.

### `src/tools.rs`
All research/command primitives and the evidence model.

- **Evidence model**: `EvidenceSource { id, title, url, domain, snippet, extract, kind }`.
- **Tool response**: `ToolResponse { ok, tool, query, context, items, sources, error }`.
- **Context builder**: `build_context()` formats a header + evidence rules + `[S#]` source blocks, trimmed to a max size.
- **Web search**: DuckDuckGo HTML endpoint, URL normalization/dedup, fetch + clean top pages, relevant-extract selection.
- **Readers**: `tool_url`/`fetch_and_clean` (HTML stripping, `html2text`, plain-text fallback).
- **GitHub**: GitHub API search (with a DDG fallback) + README fetch.
- **Wikipedia**: MediaWiki API (ES then EN) + extract fetch.
- **arXiv**: Atom API query + small XML parsing.
- **Docs**: web search constrained to common doc domains.
- **Multi**: runs several tools and merges sources (caps total sources).
- **Local library**: walks a directory for `.md/.txt`, scores by filename/path/content token matches, returns snippets.
- **Workspace**: model tools list/read/write files only inside the active conversation's workspace. Paths are relative, symbolic-link escapes are rejected, and individual files are capped at 1 MB.
- **Cmd**: `plan_cmd` (no execution) and `exec_cmd` (`bash -lc`, requires a workspace, 30s timeout, bounded stdout/stderr, captures exit code). The workspace is only the working directory and is not a shell sandbox.

### `src/storage.rs`
Persistence and data model.

- `AppConfig`: `api_url` (legacy `ps4_url` accepted), `library_path`, system profiles (`name`, `prompt`, optional `avatar` as emoji, image URL, or small `data:image` URL), `search_mode`, `multi_sources`, `reasoning_mode`.
- `Conversation` / `ChatMessage` (messages may include `reasoning` and `tool_context`).
- `Storage`: loads/saves `storage.json` under the local data dir; ensures an active conversation exists.
- Helpers: `expand_tilde`, `trim_to_chars` (context limiting), `now_ts`.
- Limits: `MAX_CONTEXT_CHARS` (12,000 chars) used when building prompts/tool context.

### `static/`
- `index.html` - layout (sidebar history, chat context bar, slash-command picker, collapsible reasoning/activity controls, Configuration modal, logs modal).
- `app.js` - UI state, slash-command keyboard navigation, streaming SSE, collapsible investigation cards, logs modal, and command confirmation flow.
- `style.css` - styling, streaming/research indicators, and reduced-motion support.

### Environment variables

| Variable | Default | Notes |
| --- | --- | --- |
| `LOCAL_AI_PORT` | `3847` | Loopback HTTP port for UI, API, and API docs. Missing/invalid values use `3847`; if it cannot bind, the server selects a free port and prints it. |
| `PS4_AI_PORT` | — | Legacy fallback, read only when `LOCAL_AI_PORT` is unset. |
| `RUST_LOG` | `info,tower_http=warn` | Optional tracing filter. |

`.env.example` is a reference only. The binary reads process environment variables and does not load `.env`; no dotenv loader is configured.

## Request flow: chat (`POST /api/chat`, SSE)

1. **Client sends** `{ messages, think, auto_tools, conversation_id?, search_mode? }`.
2. **Server snapshots config** (local AI API URL, active system prompt, search mode) and logs a request summary.
3. **Slash-command augmentation (server-side)**: if the latest user message starts with `/web|/gh|/url|/arbol|/wiki|/arxiv|/docs|/multi|/create`, the server runs the tool and appends a `[TOOL CONTEXT]` block to that message (trimmed to `MAX_CONTEXT_CHARS`) and instructs the model to cite `[S#]`. `/create` creates a workspace folder for the current conversation.
   - Special case: `/cmd <...>` returns an SSE response containing a `tool` event (plan) + a short assistant message; it does **not** execute the command.
4. **Prompt assembly**: builds OpenAI-style `messages` = system prompt + last ~16 messages (trimmed). Content is char-trimmed for safety.
5. **Model lock**: acquires `model_lock` so only one local AI request/stream runs at a time. The lock is held until the SSE stream ends.
6. **Tool-calling loop (optional, non-stream probe)** when `auto_tools` is true:
   - Sends a non-streaming request with `tools` and `tool_choice=auto`.
   - Tool names offered to the model are filtered by the configured `search_mode` (see `api.rs::allowed_tool_names`).
   - If the model returns `tool_calls`: executes each tool, emits `tool`/`meta` SSE events, appends tool results as `role:"tool"` messages, and loops (max 2 rounds).
   - If the model returns a normal final answer: emits it as `reasoning`/`delta`/`done` and ends.
   - If the server rejects tools / doesn't support them: falls back to direct streaming.
7. **Final streaming**: `POST <api_url>/chat/completions` with `stream: true`; forwards model SSE deltas as `reasoning`/`delta`/`usage`/`done` events. Handles `[DONE]`.

The client also supports a **forced search mode**: when `search_mode` is not `auto` and the user didn't type a slash command, the UI may call `/api/investigate` first, then send the enriched prompt to `/api/chat`. Multi-source mode runs configured sources concurrently.

## Evidence model

- Each research tool returns `sources: EvidenceSource[]` with stable IDs (`S1..Sn`) for that tool response.
- `build_context()` renders a human/model-readable block containing:
  - a header,
  - evidence rules (use only `[S#]`, don't invent, cite, say "Not found in reviewed sources" when missing),
  - per-source URL/domain/snippet/extract.
- The chat prompt instructs the model to cite `[S#]`. Multi-source merges re-number sources (`S1..Sn`) in the combined result.

## SSE events

### `/api/chat` events (server -> client)
- `status` - phase/message (queued, thinking, generating).
- `meta` - notes/warnings and sometimes attached sources.
- `tool` - tool-call progress (name/status/query/url) or a cmd plan payload.
- `delta` - assistant content chunk.
- `reasoning` - reasoning/thinking chunk (when provided by the model).
- `tool_calls_delta` - raw streamed tool-call deltas (best-effort passthrough).
- `usage` - token usage payload.
- `done` - completion (may include finish reason/usage).
- `error` - error message.

### `/api/investigate` events
- `status` - phase (`search`/`reading`) + human message (+ url/id).
- `results` - result list for a source/kind.
- `source` - one evidence source.
- `source_error` - per-source fetch/read error.
- `done` - final `ToolResponse` payload.
- `error` - fatal investigation error.

## Storage schema (high level)

`storage.json` (pretty-printed) contains:

```json
{
  "config": {
    "ps4_url": "http://192.168.1.9:8080/v1",
    "library_path": "~/Documents/AI_Library",
    "system_profile": "Precise Coding",
    "system_profiles": [{ "name": "...", "prompt": "..." }],
    "search_mode": "auto",
    "multi_sources": ["web", "wikipedia", "github", "docs"]
  },
  "conversations": [
    {
      "id": "uuid",
      "title": "...",
      "created_at": 0,
      "updated_at": 0,
      "messages": [
        { "role": "user|assistant|system|tool", "content": "...", "reasoning": "...", "tool_context": "..." }
      ]
    }
  ],
  "active_conversation_id": "uuid"
}
```

Notes:
- The server saves the full `Storage` on config/history changes. The API accepts only the messages supplied by the client for the target conversation; it never pulls messages from other chats, and `conversation_id` is validated against stored chats (no fallback to the active chat). The UI keeps token usage in per-chat buckets, switching chats restores that chat's own counters, and streaming from one chat cannot render into another.
- `MAX_CONTEXT_CHARS` limits how much tool/user content is injected into prompts.
- Logs are not persisted. 

## Design choices / constraints

- **Single model lock**: avoids overloading a single local AI model instance.
- **Local-first**: binds to localhost, stores data locally, no external DB.
- **Evidence-first**: tools return extracts/snippets and the model is prompted to cite `[S#]`.
- **Safe-ish cmd**: plan/confirm/execute split, timeout, bounded output (still inherently risky).
- **No secrets in repo**: config lives in the user's local data dir. 

## Known limitations

- No authentication or multi-user support.
- DuckDuckGo HTML scraping and some extractors can break or be rate-limited.
- Local library search is simple token matching over `.md/.txt` (not a vector index).
- The tool-calling probe assumes OpenAI-compatible tool-call semantics; unsupported servers fall back to streaming. 
- The frontend is a single `static/app.js` file (no bundler, no ES modules yet). Extracting it into ES modules would be a good future refactor.

The project is under active development; prefer small, well-tested changes and update the documentation alongside behavior changes.