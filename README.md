# IChatty

IChatty is a local chat UI for any OpenAI-compatible local AI model or server. Its Rust backend serves a lightweight web interface and keeps configuration and conversations on the user's machine.

The app is a native Rust binary (Axum) that serves an embedded web UI, proxies chat requests to a configurable local AI endpoint, and adds tool-augmented research (web/GitHub/Wikipedia/arXiv/docs/local files) with evidence citations.

## Features

- **Chat UI** served locally (embedded static assets, no Node build step).
- **Local AI proxy** via OpenAI-compatible `POST /v1/chat/completions` (works with any compatible local model server).
- **SSE streaming** of model output to the browser.
- **Tool-augmented research** with evidence sources labeled `[S1]`, `[S2]`, etc.
  - Built-in tools (slash commands): `/web`, `/gh`, `/wiki`, `/arxiv`, `/docs`, `/url`, `/arbol`, `/multi`, `/cmd` (plan only), `/create`.
- **Automatic tool-calling loop** (server-side) when the model supports OpenAI-style tool calls; falls back to direct streaming when it doesn't.
- **Workspace-aware coding tools**: create a per-chat project folder with `/create`; the model can list, read, and write files there. A right-hand file explorer opens automatically, with a read-only preview; shell commands require explicit confirmation.
- **Slash-command picker** with keyboard navigation, plus independent toggles for reasoning and tool activity.
- **Live task progress** while the assistant thinks, researches, or changes workspace files; scrolling up pauses follow-to-bottom and offers a jump-to-latest button.
- **Completion notifications** in the app, with optional browser/desktop notifications, and editable conversation titles in history.
- **Parallel multi-source research** to gather evidence from configured sources concurrently.
- **Search mode** configurable (auto/web/github/wikipedia/arxiv/docs/arbol/multi) in the Configuration modal.
- **Local library search** (`/arbol`) over `.md` and `.txt` files in a configured folder.
- **Command planning/execution with confirmation** (`/cmd` plans; execution happens only after an explicit UI action).
- **Conversation history** stored locally (create/list/load/rename/delete), with isolated context: each chat sends only its own messages to the model, and token counters are tracked per chat and reset on switch.
- **Assistant profiles** (name, system prompt, and photo/emoji; editable in the UI, persisted locally, shown beside assistant messages).
- **Basic observability**: health check, per-chat token stats (from model usage), a chat context bar showing the active chat's title/message/token counts, and an in-memory API log split by chat.

## Architecture (high level)

```text
+---------------------------+        HTTP/SSE         +----------------------+
|  Browser UI (static/)     | <---------------------> |  Rust server (Axum)  |
|  index.html/app.js/css    |  /api/*  +  / (assets)  |  app.rs/api.rs/frontend.rs |
+-------------+-------------+                         +----+-----------+-----+
              |                                            |           |
              | user message / tool click                  |           |
              v                                            v           v
     +-------------------+                      +----------------+  +------------------+
     | /api/chat (SSE)   |                      |  tools.rs      |  |  storage.rs      |
     | /api/investigate  |--- calls ----------> |  web/github/   |  |  config + history|
     | /api/tools/*      |                      |  wiki/arxiv/   |  |  ~/.local/share/ |
     +---------+---------+                      |  docs/arbol/cmd|  |  ps4-ai/         |
               |                                +----------------+  +------------------+
               | OpenAI-compatible JSON/SSE
               v
    +---------------------------------------------+
    |  Local AI server (OpenAI-compatible API)    |
    |  e.g. http://192.168.1.9:8080/v1            |
    +---------------------------------------------+
```

## Quick start

### Prerequisites

- Rust toolchain (stable) with `cargo`.
- A reachable OpenAI-compatible local AI server (`POST /v1/chat/completions` and `GET /v1/models`).
- Linux desktop is the primary target (the app tries to open a Chrome/Chromium app window; falls back to `xdg-open`).

### Run (dev)

```bash
cargo run
```

The server binds to `127.0.0.1:3847` by default. If that port is taken, it picks a random free port and prints the URL.

Optional port override:

```bash
LOCAL_AI_PORT=3847 cargo run
```

Environment variables:

| Variable | Default | Effect |
| --- | --- | --- |
| `LOCAL_AI_PORT` | `3847` | Local HTTP port for the UI and API. Missing/invalid values use `3847`; if the port is occupied, IChatty selects a free port and prints its URL. |
| `PS4_AI_PORT` | — | Legacy fallback for the port; read only when `LOCAL_AI_PORT` is unset. |
| `RUST_LOG` | `info,tower_http=warn` | Optional tracing filter, for example `RUST_LOG=debug`. |

`.env.example` lists the supported variables, but IChatty does **not** automatically load `.env` files. Export the variables in the process environment. If both port variables are unset, the default remains `3847`.

### Build (release)

```bash
cargo build --release
./target/release/ichatty
```

## Configuration

You can configure the app from the UI (Configuration modal) or by editing the stored config file.

- **Local AI API URL**: OpenAI-compatible base URL, default `http://192.168.1.9:8080/v1`. Point it at any local or self-hosted compatible server.
- **Library path** (for `/arbol`): default `~/Documents/AI_Library`.
- **Assistants**: selectable/editable profiles with a custom name, system prompt, and photo (upload a local image, an image URL, or an emoji). Uploaded photos are resized to 128×128 JPEG and stored in the local config. The active assistant's name and avatar appear in the top bar, sidebar, and message headers.
- **Search mode**: `auto`, `web`, `github`, `wikipedia`, `arxiv`, `docs`, `arbol`, `multi`.
- **Reasoning mode**: `auto` (model decides), `off` (never), `on` (force thinking).
- **Multi-source list**: used by `/multi` and multi search (default: web, wikipedia, github, docs).

Configuration and history are persisted to:

```text
~/.local/share/ps4-ai/storage.json
```

(The `ps4-ai` data directory is retained for compatibility with existing installs; the executable is named `ichatty`. Resolved via `dirs::data_local_dir()`, typically `~/.local/share` on Linux.)

## How to use

- Type a normal message to chat with the configured local AI model.
- Type `/` in the composer to search and select a tool; use the arrow keys and Enter/Tab, or click a suggestion.
- Use slash commands to force a tool:
  - `/web <query>` - DuckDuckGo search + reads top sources.
  - `/gh <query>` - GitHub repo search + README excerpts.
  - `/wiki <query>` - Wikipedia (ES then EN) extracts.
  - `/arxiv <query>` - arXiv paper search + abstracts.
  - `/docs <query>` - doc-focused web search (docs.rs, MDN, Python docs, etc.).
  - `/url <https://...>` - fetch and clean a single page.
  - `/arbol <query>` - search local `.md/.txt` library.
  - `/multi <query>` - combine multiple sources.
  - `/cmd <command>` - **plan** a local shell command (does not execute). The UI shows a confirmation step; only then is `/api/tools/cmd/exec` called.
  - `/create` - create a workspace folder for the current chat. Commands executed via `/api/tools/cmd/exec` then run with that folder as the working directory (e.g. `python3 script.py` runs inside the folder).
    - After creating it, ask the assistant to inspect, create, or edit project files. File tools are restricted to that chat's workspace and files are limited to 1 MB.

The assistant is instructed to answer using tool evidence and cite sources as `[S1]`, `[S2]`, etc.

## Data & logs

- **Persistent**: `~/.local/share/ps4-ai/storage.json` (config + conversations).
- **In-memory only**: `/api/logs` keeps a ring buffer (max 200 entries) of recent request/response metadata for debugging. Entries are split by `chat_id`; they cannot be cleared (deleting a chat removes its logs).

## Safety notes

- `/cmd` executes commands locally via `bash -lc` with a **30s timeout** and bounded output. Treat it as dangerous:
  - The server plans commands separately (`/api/tools/cmd/plan`) and executes only on `/api/tools/cmd/exec`.
  - Execution requires an existing chat workspace and explicit confirmation. The workspace is the working directory, **not** a sandbox: shell commands may still access other local files. Do not run untrusted commands.
  - Model file tools can only read/write relative paths inside the active chat workspace; they reject traversal and symbolic-link escapes.
  - Never run untrusted commands. Review every command before confirming.
- The configured API URL and tool fetchers make network requests. Only point the app at a server you trust.
- There is no authentication; the server listens on localhost only. Do not expose it to untrusted networks.

## Development

See:
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) - module and request-flow details.
- [`docs/TOOLS.md`](docs/TOOLS.md) - tool contracts and how to add a new tool.
- [`CONTRIBUTING.md`](CONTRIBUTING.md) - setup, conventions, and a manual smoke-test checklist.
- OpenAPI JSON: `http://127.0.0.1:<port>/api-docs/openapi.json`; Swagger UI: `http://127.0.0.1:<port>/swagger-ui` (same local port as the app).

Swagger UI assets are embedded in the binary at build time; they are not loaded from a CDN at runtime. The first dependency build may download the upstream Swagger UI archive unless a local build cache is already available.

Useful commands:

```bash
cargo fmt
cargo clippy
cargo test
cargo run
```

## Contributing

Small, focused PRs are welcome. Please read [`CONTRIBUTING.md`](CONTRIBUTING.md) and avoid committing secrets, personal paths, or local `storage.json` data.
test
