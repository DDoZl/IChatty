# Contributing

Thanks for helping improve IChatty. Focused, clearly explained, and well-verified changes make it easier for everyone to understand and maintain the project.

## Ground rules

- **No secrets**: never commit API keys, tokens, private URLs, or personal data.
- **No personal data**: do not commit `~/.local/share/ps4-ai/storage.json` (legacy data directory name kept for compatibility) or any real chat history.
- **Be safe with `/cmd`**: do not weaken the plan/confirm/execute model or add silent command execution.
- **Keep it local-first**: the server should continue to bind to localhost by default.
- **Prefer evidence**: research/tool outputs should include verifiable sources (`[S#]`).

## Setup

### Prerequisites

- Rust stable toolchain (`rustup`, `cargo`).
- A reachable OpenAI-compatible local AI server for end-to-end chat tests (optional for UI/tool-only work).

### Run locally

```bash
cargo run
```

The app prints the local URL (default `http://127.0.0.1:3847`). To override the port:

```bash
LOCAL_AI_PORT=3847 cargo run
```

Supported environment variables:

| Variable | Default | Effect |
| --- | --- | --- |
| `LOCAL_AI_PORT` | `3847` | Local HTTP port for the UI and API; missing/invalid values use `3847`, and an occupied port triggers free-port selection. |
| `PS4_AI_PORT` | — | Legacy port fallback, used only when `LOCAL_AI_PORT` is unset. |
| `RUST_LOG` | `info,tower_http=warn` | Optional tracing filter. |

`.env.example` is a reference template. The application does not load `.env` files; set variables in the environment of the process that starts IChatty.

### Useful dev commands

```bash
cargo fmt
cargo clippy --all-targets --all-features
cargo test
cargo build --release
```

> Note: there may be limited automated tests today; manual smoke testing is important.

## Project layout

- `src/main.rs` - minimal binary entry point.
- `src/app.rs` - app bootstrap, shared state, server binding, and top-level router composition.
- `src/api.rs` - API router, HTTP handlers, chat orchestration, SSE, tool-calling loop, and OpenAPI metadata.
- `src/frontend.rs` - embedded static asset serving.
- `src/tools.rs` - research tools, evidence/context building, local search, cmd plan/exec.
- `src/storage.rs` - config/history persistence (`storage.json`).
- `static/` - embedded UI (`index.html`, `app.js`, `style.css`).
- `docs/` - architecture and tool documentation.

## Coding conventions

- **Rust**: follow `rustfmt` defaults; prefer `clippy`-clean code.
- **Errors**: return user-readable errors; avoid panics in request paths.
- **Trimming**: respect `MAX_CONTEXT_CHARS` when adding content to prompts/context.
- **Network calls**: set reasonable timeouts and handle non-200 responses.
- **Tools**: return `ToolResponse` with evidence sources (`S1..Sn`) and a clear `context`.
- **Naming**: keep tool names consistent across slash command, HTTP endpoint, model tool schema, and dispatcher.
- **UI**: keep it dependency-free (vanilla JS/CSS) unless there's a strong reason.
- **Docs**: update `README.md` / `docs/*` when behavior or endpoints change.

## How to add a tool (quick checklist)

1. Implement `tool_xxx` in `src/tools.rs` returning `ToolResponse` with evidence.
2. Add an API handler + route (`src/api.rs`); routes are composed by `src/app.rs`.
3. (Optional) Add slash-command parsing in `maybe_run_slash_tool()`.
4. (Optional) Add model tool schema in `tool_definitions()` and dispatch in `execute_tool_call()`.
5. (Optional) Extend `/api/investigate` for streaming progress.
6. Update the UI (`static/`) and docs (`docs/TOOLS.md`, README).

See [`docs/TOOLS.md`](docs/TOOLS.md) for details.

## Manual smoke test checklist

Run `cargo run` and verify the basics in a browser:

- [ ] App loads at the printed localhost URL.
- [ ] **Health** shows local AI status (or a clear offline/error state when the server is unreachable).
- [ ] **Config**: change local AI API URL / library path / assistant / search mode, refresh, confirm it persists.
- [ ] **Chat**: send a normal message; response streams via SSE; no UI freeze.
- [ ] **Slash tools**: try `/web <query>`, `/gh <query>`, `/wiki <query>`, `/arxiv <query>`, `/docs <query>`, `/url <https://...>`, `/arbol <query>`, `/multi <query>`.
- [ ] Evidence appears as sources and the answer cites `[S#]` when context is provided.
- [ ] **Forced search mode** (non-auto) runs investigation then answers.
- [ ] **History**: new chat, reload, open previous conversation, delete conversation.
- [ ] **Cmd safety**: `/cmd echo hello` creates a plan only; execution requires explicit confirmation; output is shown; no auto-run.
- [ ] **Logs**: logs endpoint/view shows recent entries; clear logs works.

If you don't have a local AI server available, at least verify the UI loads, config/history persists, local `/arbol` works on a test folder, and tool endpoints return sensible errors.

## Pull request guidelines

- Keep PRs **small and focused** (one fix/feature at a time).
- Describe the problem, the approach, and any tradeoffs.
- Include manual test notes (what you ran, with/without a local AI server).
- Add screenshots/GIFs for UI changes.
- Don't commit generated clutter or local data (`target/`, `storage.json`, logs).
- If you change endpoints, tool names, or config fields, update the docs in the same PR.

## Reporting issues

When filing a bug, include:
- OS, Rust version (`rustc -V`), and how you ran the app.
- The local AI server/model type/version (if relevant) and whether tool-calling is supported.
- Steps to reproduce, expected vs actual behavior.
- Relevant logs from the UI `/api/logs` view (redact personal paths/URLs as needed). 

Be kind and constructive. Clear reports and focused changes help everyone collaborate.