# Tools

This project exposes "tools" in three ways:

1. **Slash commands** in chat (server-side augmentation in `api.rs::maybe_run_slash_tool`).
2. **HTTP tool endpoints** (`/api/tools/*`) used by the UI / integrations.
3. **Model tool calls** (OpenAI-style `tools` schema) that the server executes during the `/api/chat` tool loop.

All research tools return a common `ToolResponse` with evidence sources (`[S1]`, `[S2]`, ...).

## Common response shape

```json
{
  "ok": true,
  "tool": "web",
  "query": "...",
  "context": "<tool header> + evidence rules + [S#] source entries...",
  "items": [{ "title": "...", "url": "...", "snippet": "..." }],
  "sources": [
    {
      "id": "S1",
      "title": "...",
      "url": "https://...",
      "domain": "example.com",
      "snippet": "...",
      "extract": "...",
      "kind": "web|web-ref|github|wikipedia|arxiv|docs|url|local"
    }
  ],
  "error": null
}
```

Notes:
- `context` is built by `tools::build_context()` (tool header + evidence rules + source entries) and is trimmed to `MAX_CONTEXT_CHARS` (12,000 chars).
- The model/UI should cite facts as `[S#]`.
- Some tools add lightweight reference sources (e.g. `web-ref`) without a full extract.

## Built-in tools

### `/web <query>` (web search + read)
- **Endpoint**: `POST /api/tools/web` `{ "query": string }`
- **Implementation**: `tools::tool_web` + `search_duckduckgo` + `fetch_and_clean`.
- **Behavior**: searches DuckDuckGo (HTML), dedupes/normalizes URLs, fetches top pages (up to ~3) and extracts relevant snippets; returns evidence sources and a combined context.
- **Output**: `items` = selected results; `sources` = fetched pages (`web`) plus refs (`web-ref`).

### `/gh <query>` (GitHub repos)
- **Endpoint**: `POST /api/tools/github` `{ "query": string }`
- **Implementation**: `tools::tool_github` (`search_github_repos`, `fetch_github_readme`).
- **Behavior**: queries GitHub repo search API (sorted by stars). On API failure, falls back to `site:github.com` DuckDuckGo search. Fetches READMEs for top repos when possible.
- **Output**: repo items and `github` evidence sources with README extracts.

### `/wiki <query>` (Wikipedia)
- **Endpoint**: `POST /api/tools/wikipedia` `{ "query": string }`
- **Implementation**: `tools::tool_wikipedia` (MediaWiki API, ES then EN).
- **Behavior**: searches Wikipedia, fetches plain-text extracts, picks relevant extract. Falls back to web search `site:wikipedia.org <query>` if no API results.
- **Output**: `wikipedia` sources with extracts.

### `/arxiv <query>` (arXiv papers)
- **Endpoint**: `POST /api/tools/arxiv` `{ "query": string }`
- **Implementation**: `tools::tool_arxiv` (arXiv Atom API) + minimal XML parsing.
- **Behavior**: returns top papers with summaries; extracts a relevant snippet from the abstract/summary.
- **Output**: `arxiv` sources.

### `/docs <query>` (documentation-focused search)
- **Endpoint**: `POST /api/tools/docs` `{ "query": string }`
- **Implementation**: `tools::tool_docs` (wraps `tool_web` with a site-constrained query).
- **Behavior**: biases search toward common doc domains (`docs.rs`, `doc.rust-lang.org`, `developer.mozilla.org`, `docs.python.org`).
- **Output**: same shape as web, but `tool` is `docs` and sources are marked `docs`.

### `/url <url>` (read a page)
- **Endpoint**: `POST /api/tools/url` `{ "query": string }` (the URL is passed as `query`)
- **Implementation**: `tools::tool_url` + `fetch_and_clean`.
- **Behavior**: normalizes missing scheme to `https://`, downloads the page, strips noisy HTML tags, converts to text/markdown-ish content, returns a single evidence source (`S1`).
- **Output**: one `url` source containing the extracted content (trimmed).

### `/arbol <query>` (local library search)
- **Endpoint**: `POST /api/tools/arbol` `{ "query": string, "library_path"?: string }`
- **Implementation**: `tools::tool_arbol` / `search_arbol_blocking`.
- **Behavior**: scans `library_path` (default from config, `~` expanded) for `.md` and `.txt` files, scores matches by filename/path/content tokens, returns top snippets.
- **Output**: `local` sources with `local://<relative-path>` URLs and file snippets.

### `/multi <query>` (multi-source research)
- **Endpoint**: `POST /api/tools/multi` `{ "query": string, "sources"?: string[], "library_path"?: string }`
- **Implementation**: `tools::tool_multi` (also used by `/api/investigate` with streaming progress).
- **Behavior**: runs selected sources concurrently (`web`, `github`, `wikipedia`, `arxiv`, `docs`, `arbol`), then merges in configured order, re-numbers merged sources to `S1..Sn`, and caps total sources (max ~8).
- **Config default**: `config.multi_sources` (default: web, wikipedia, github, docs).
- **Output**: combined `multi` context with per-source notes.

### `/cmd <command>` (plan/execute with confirmation)
- **Plan endpoint**: `POST /api/tools/cmd/plan` `{ "command": string }` -> `tools::plan_cmd`.
- **Execute endpoint**: `POST /api/tools/cmd/exec` `{ "command": string }` -> `tools::exec_cmd`. Execution requires an existing workspace for the selected conversation and runs with that directory as cwd.
- **Behavior**:
  - Planning returns `{ command, shell: "bash -lc", note }` and does not run anything.
  - Execution runs locally with `bash -lc`, **30s timeout**, kills on timeout, and trims stdout/stderr to 8000 chars.
- **Safety**: execution must only be triggered after explicit user confirmation in the UI. Treat commands as untrusted input.
  - Cwd is not a sandbox: a shell command can still read/write elsewhere on the machine. Only confirm commands you trust.

### `/create` (workspace folder for the chat)
- **Endpoint**: handled server-side in `api.rs::maybe_run_slash_tool` (slash command, no HTTP route).
- **Behavior**: creates a workspace folder for the current conversation at `Storage::workspace_dir(chat_id)` (under the data dir, `workspaces/<chat_id>`) and returns its path in the `[TOOL CONTEXT]` block.
- **UI**: opens the chat's right-hand file explorer. Select a file to see a read-only preview; the Files button toggles the panel.
- **Explorer endpoints**: `POST /api/workspace/list` `{ "conversation_id": string, "path"?: string }` and `POST /api/workspace/read` `{ "conversation_id": string, "path": string }`. They only expose workspaces for existing conversations and reuse the same relative-path and symlink protections as model file tools.
- **Command execution cwd**: `POST /api/tools/cmd/exec` resolves the current conversation's workspace folder (if it exists) and runs commands with that folder as the working directory. For Python, `python3 hola.py` then runs inside the folder.
- **Model file tools**: `workspace_list`, `workspace_read`, and `workspace_write` are available during auto tool-calling. They operate only on relative workspace paths, reject symlink escapes, and cap files at 1 MB.

## Model tool-calling names

When `POST /api/chat` runs the auto tool loop, it advertises these tool names to the model (see `api.rs::tool_definitions()`):

- `web_search` -> `tools::tool_web`
- `github_search` -> `tools::tool_github`
- `wikipedia_search` -> `tools::tool_wikipedia`
- `arxiv_search` -> `tools::tool_arxiv`
- `docs_search` -> `tools::tool_docs`
- `read_url` -> `tools::tool_url`
- `search_arbol` -> `tools::tool_arbol`
- `multi_search` -> `tools::tool_multi`
- `workspace_list`, `workspace_read`, `workspace_write` -> scoped file operations in the current chat workspace
- `propose_cmd` -> returns a command plan (no execution)

The local AI model must support OpenAI-compatible tool calls; otherwise the server falls back to normal streaming.

Allowed tool names are filtered by the configured `search_mode` (see `api.rs::allowed_tool_names`); in `auto` mode all tools are advertised.

## How to add a new tool

Adding a tool usually touches several places. Use this checklist:

1. **Implement the tool in `src/tools.rs`**
   - Add a `pub async fn tool_xxx(...) -> ToolResponse` (or a pure planner/executor like `plan_cmd`).
   - Return evidence as `EvidenceSource` entries with stable per-response IDs (`S1..Sn`) and a helpful `context` built via `build_context()`.
   - Keep outputs trimmed and resilient to network/parse errors.

2. **Expose an HTTP endpoint (if needed) in `src/api.rs`**
   - Add a request struct (or reuse `ToolQuery`/`MultiQuery`).
   - Add a handler like `pub async fn tool_xxx(...) -> impl IntoResponse` that calls the `tools::` function.
   - Wire the route in `src/main.rs` (`/api/tools/xxx`).

3. **Add slash-command support (optional)**
   - Update `api.rs::maybe_run_slash_tool()` to parse `/xxx ...` and call the tool.
   - If the tool needs streaming progress like investigate, extend `api.rs::investigate()` (the `kind` match) and the UI.

4. **Expose to model tool-calling (optional)**
   - Add a schema entry in `api.rs::tool_definitions()`.
   - Map the tool name in `api.rs::execute_tool_call()`.
   - Keep argument names simple and consistent (`query`, `url`, etc.).

5. **Update the UI (`static/app.js`, `static/index.html`)**
   - Add slash commands to the frontend `SLASH_COMMANDS` catalog and document them.
   - Handle rendering of results/sources if the tool has a special shape.

6. **Document it**
   - Update this file and the README feature/usage lists.

### Design guidelines for new tools

- Prefer **evidence over assertions**: include URLs/paths and extracts.
- Be explicit about uncertainty; return `ok: false` with a clear `error` when appropriate.
- Never execute dangerous actions without a confirmation path.
- Avoid logging secrets; keep `/api/logs` metadata minimal.
- Respect size limits (`MAX_CONTEXT_CHARS`) to protect the local AI model's context window.

## Manual verification tips

- Call the endpoint directly (example):

```bash
curl -s http://127.0.0.1:3847/api/tools/web \
  -H 'content-type: application/json' \
  -d '{"query":"rust axum sse example"}' | jq '.ok,.tool,.sources|length'
```

- For `/cmd`, test planning and execution separately and only with a harmless command after confirmation.