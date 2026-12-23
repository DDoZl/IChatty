use crate::storage::{expand_tilde, trim_to_chars, MAX_CONTEXT_CHARS};
use anyhow::{anyhow, Context, Result};
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    path::{Component, Path, PathBuf},
    process::Stdio,
};
use tokio::process::Command;
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceSource {
    pub id: String,
    pub title: String,
    pub url: String,
    pub domain: String,
    pub snippet: String,
    pub extract: String,
    pub kind: String, // web | github | local | url
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolResponse {
    pub ok: bool,
    pub tool: String,
    pub query: String,
    pub context: String,
    pub items: Vec<WebResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<EvidenceSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn evidence_rules() -> &'static str {
    "EVIDENCE RULES (mandatory):\n- Use ONLY the evidence listed as [S#].\n- Do not invent URLs, repos, APIs, versions, or data not present.\n- If a claim is not supported, label it as an inference.\n- If evidence is missing, reply exactly: \"Not found in reviewed sources\" and explain what was missing.\n- When stating facts, cite the source [S#].\n"
}

pub fn build_context(header: &str, sources: &[EvidenceSource], extra: &str) -> String {
    let mut ctx = String::new();
    ctx.push_str(header);
    ctx.push_str("\n");
    ctx.push_str(evidence_rules());
    if !extra.trim().is_empty() {
        ctx.push_str("\nNOTE:\n");
        ctx.push_str(extra.trim());
        ctx.push('\n');
    }
    ctx.push_str("\nSOURCES:\n");
    if sources.is_empty() {
        ctx.push_str("(no verified sources)\n");
    }
    for s in sources {
        ctx.push_str(&format!("[{}] {}\n", s.id, s.title));
        if !s.url.is_empty() {
            ctx.push_str(&format!("URL: {}\n", s.url));
        }
        if !s.domain.is_empty() {
            ctx.push_str(&format!("Domain: {}\n", s.domain));
        }
        if !s.snippet.is_empty() {
            ctx.push_str(&format!("Summary: {}\n", s.snippet));
        }
        if !s.extract.is_empty() {
            ctx.push_str("Excerpt:\n");
            ctx.push_str(&s.extract);
            ctx.push('\n');
        }
        ctx.push('\n');
    }
    trim_to_chars(&ctx, MAX_CONTEXT_CHARS)
}

pub fn domain_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_string()))
        .unwrap_or_default()
}

fn tokenize_query(query: &str) -> Vec<String> {
    query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .filter(|t| t.len() >= 2)
        .map(|s| s.to_string())
        .collect()
}

fn score_text(text: &str, tokens: &[String]) -> i32 {
    let lower = text.to_lowercase();
    let mut score = 0i32;
    for t in tokens {
        if lower.contains(t) {
            score += 1;
        }
    }
    score
}

pub fn pick_relevant_extract(content: &str, query: &str, max_chars: usize) -> String {
    let tokens = tokenize_query(query);
    let lines: Vec<&str> = content.lines().collect();
    if lines.is_empty() {
        return String::new();
    }
    if tokens.is_empty() {
        return trim_to_chars(&compact_text(content), max_chars);
    }

    let mut best_idx = 0usize;
    let mut best_score = -1i32;
    for (i, line) in lines.iter().enumerate() {
        let s = score_text(line, &tokens);
        if s > best_score {
            best_score = s;
            best_idx = i;
        }
    }
    // if nothing matched, return head
    if best_score <= 0 {
        return trim_to_chars(&compact_text(&lines.iter().take(60).cloned().collect::<Vec<_>>().join("\n")), max_chars);
    }

    let start = best_idx.saturating_sub(6);
    let end = (best_idx + 28).min(lines.len());
    let mut snippet = lines[start..end].join("\n");
    // include a bit of head for context on docs
    if start > 8 {
        let head = lines.iter().take(8).cloned().collect::<Vec<_>>().join("\n");
        snippet = format!("(start)\n{}\n...\n(relevant section)\n{}", head, snippet);
    }
    trim_to_chars(&compact_text(&snippet), max_chars)
}

pub async fn tool_web(client: &reqwest::Client, query: &str) -> ToolResponse {
    let q = query.trim();
    if q.is_empty() {
        return ToolResponse { ok: false, tool: "web".into(), query: q.into(), context: String::new(), items: vec![], sources: vec![], error: Some("Empty query".into()) };
    }
    let search_res = match search_duckduckgo(client, q, 6).await {
        Ok(items) if !items.is_empty() => Ok(items),
        Ok(_) => {
            // retry with simplified query
            let simplified: String = q.split_whitespace().take(8).collect::<Vec<_>>().join(" ");
            search_duckduckgo(client, &simplified, 6).await
        }
        Err(e) => Err(e),
    };
    match search_res {
        Ok(items) => {
            let mut sources: Vec<EvidenceSource> = Vec::new();
            let mut seen: HashSet<String> = HashSet::new();
            let mut selected: Vec<WebResult> = Vec::new();
            for it in items.iter() {
                let norm = normalize_result_url(&it.url);
                if norm.is_empty() || seen.contains(&norm) { continue; }
                seen.insert(norm.clone());
                selected.push(WebResult { title: it.title.clone(), url: norm.clone(), snippet: it.snippet.clone() });
                if selected.len() >= 4 { break; }
            }

            // Phase 2: fetch top 2-3 pages for real evidence
            let fetch_n = selected.len().min(3);
            for (idx, item) in selected.iter().take(fetch_n).enumerate() {
                let id = format!("S{}", idx + 1);
                match fetch_and_clean(client, &item.url).await {
                    Ok((title, text)) => {
                        let extract = pick_relevant_extract(&text, q, 1800);
                        sources.push(EvidenceSource {
                            id,
                            title: if title.is_empty() { item.title.clone() } else { title },
                            url: item.url.clone(),
                            domain: domain_of(&item.url),
                            snippet: item.snippet.clone(),
                            extract,
                            kind: "web".into(),
                        });
                    }
                    Err(_) => {
                        // fallback to snippet-only evidence
                        sources.push(EvidenceSource {
                            id,
                            title: item.title.clone(),
                            url: item.url.clone(),
                            domain: domain_of(&item.url),
                            snippet: item.snippet.clone(),
                            extract: item.snippet.clone(),
                            kind: "web".into(),
                        });
                    }
                }
            }
            // Add remaining results as lightweight references (no full fetch) if we have room
            for (j, item) in selected.iter().skip(fetch_n).enumerate() {
                let id = format!("S{}", fetch_n + j + 1);
                sources.push(EvidenceSource {
                    id,
                    title: item.title.clone(),
                    url: item.url.clone(),
                    domain: domain_of(&item.url),
                    snippet: item.snippet.clone(),
                    extract: String::new(),
                    kind: "web-ref".into(),
                });
            }

            let header = format!("WEB RESEARCH (DuckDuckGo + source reading) for: {}", q);
            let extra = if sources.is_empty() { "No useful results found.".to_string() } else { format!("Reviewed {} result(s) and read {} source(s) in depth.", selected.len(), fetch_n) };
            let context = build_context(&header, &sources, &extra);
            ToolResponse {
                ok: true,
                tool: "web".into(),
                query: q.into(),
                context,
                items: selected,
                sources,
                error: None,
            }
        }
        Err(e) => ToolResponse {
            ok: false,
            tool: "web".into(),
            query: q.into(),
            context: String::new(),
            items: vec![],
            sources: vec![],
            error: Some(format!("Web search error: {e}")),
        },
    }
}

pub async fn search_duckduckgo(client: &reqwest::Client, query: &str, limit: usize) -> Result<Vec<WebResult>> {
    let url = format!("https://html.duckduckgo.com/html/?q={}", urlencoding::encode(query));
    let resp = client
        .get(&url)
        .header("Accept", "text/html,application/xhtml+xml")
        .header("Accept-Language", "es-ES,es;q=0.9,en;q=0.8")
        .header("Referer", "https://html.duckduckgo.com/")
        .send()
        .await
        .context("Could not query DuckDuckGo")?
        .error_for_status()
        .context("DuckDuckGo returned HTTP error")?;
    let body = resp.text().await.context("Could not read DuckDuckGo response")?;
    parse_ddg_results(&body, limit)
}

fn parse_ddg_results(html: &str, limit: usize) -> Result<Vec<WebResult>> {
    let doc = Html::parse_document(html);
    let result_sel = Selector::parse(".result").map_err(|_| anyhow!("invalid .result selector"))?;
    let title_sel = Selector::parse(".result__a, a.result__a").map_err(|_| anyhow!("invalid title selector"))?;
    let snippet_sel = Selector::parse(".result__snippet").map_err(|_| anyhow!("invalid snippet selector"))?;

    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for result in doc.select(&result_sel) {
        let title_el = match result.select(&title_sel).next() {
            Some(el) => el,
            None => continue,
        };
        let title = clean_text(&title_el.text().collect::<Vec<_>>().join(" "));
        let raw_href = title_el.value().attr("href").unwrap_or_default();
        let url = normalize_ddg_url(raw_href);
        let url = normalize_result_url(&url);
        if title.is_empty() || url.is_empty() || !url.starts_with("http") {
            continue;
        }
        if seen.contains(&url) {
            continue;
        }
        seen.insert(url.clone());
        let snippet = result
            .select(&snippet_sel)
            .next()
            .map(|el| clean_text(&el.text().collect::<Vec<_>>().join(" ")))
            .unwrap_or_default();
        out.push(WebResult { title, url, snippet });
        if out.len() >= limit {
            break;
        }
    }
    Ok(out)
}

fn normalize_ddg_url(href: &str) -> String {
    if href.is_empty() {
        return String::new();
    }
    if href.contains("uddg=") {
        if let Some(pos) = href.find("uddg=") {
            let rest = &href[pos + 5..];
            let end = rest.find('&').unwrap_or(rest.len());
            let encoded = &rest[..end];
            if let Ok(decoded) = urlencoding::decode(encoded) {
                return decoded.to_string();
            }
        }
    }
    if href.starts_with("//") {
        return format!("https:{}", href);
    }
    href.to_string()
}

pub fn normalize_result_url(url: &str) -> String {
    let u = url.trim();
    if u.is_empty() { return String::new(); }
    if let Ok(parsed) = url::Url::parse(u) {
        // drop obvious tracking params for dedupe but keep meaningful query
        let host = parsed.host_str().unwrap_or("").to_string();
        if host.is_empty() { return u.to_string(); }
        let mut clean = parsed.clone();
        // keep query as-is for now (can contain important ids); just normalize
        clean.set_fragment(None);
        return clean.to_string();
    }
    u.to_string()
}
pub async fn tool_url(client: &reqwest::Client, target: &str) -> ToolResponse {
    let target = target.trim();
    if target.is_empty() {
        return ToolResponse { ok: false, tool: "url".into(), query: target.into(), context: String::new(), items: vec![], sources: vec![], error: Some("Empty URL".into()) };
    }
    let normalized = if target.starts_with("http://") || target.starts_with("https://") {
        target.to_string()
    } else {
        format!("https://{}", target)
    };
    match fetch_and_clean(client, &normalized).await {
        Ok((title, text)) => {
            let source = EvidenceSource {
                id: "S1".into(),
                title: if title.is_empty() { normalized.clone() } else { title.clone() },
                url: normalized.clone(),
                domain: domain_of(&normalized),
                snippet: "Content read directly from the URL".into(),
                extract: trim_to_chars(&text, 9000),
                kind: "url".into(),
            };
            let header = format!("URL READ: {}", normalized);
            let context = build_context(&header, &[source.clone()], "Use only the content extracted from this page.");
            ToolResponse {
                ok: true,
                tool: "url".into(),
                query: normalized.clone(),
                context,
                items: vec![WebResult { title: if title.is_empty() { normalized.clone() } else { title }, url: normalized, snippet: "Extracted and cleaned content".into() }],
                sources: vec![source],
                error: None,
            }
        }
        Err(e) => ToolResponse {
            ok: false,
            tool: "url".into(),
            query: normalized,
            context: String::new(),
            items: vec![],
            sources: vec![],
            error: Some(format!("Error reading URL: {e}")),
        },
    }
}

pub async fn fetch_and_clean(client: &reqwest::Client, url: &str) -> Result<(String, String)> {
    let resp = client
        .get(url)
        .header("Accept", "text/html,application/xhtml+xml,text/plain;q=0.9,*/*;q=0.8")
        .header("Accept-Language", "es-ES,es;q=0.9,en;q=0.8")
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .context("Could not download URL")?
        .error_for_status()
        .context("URL returned HTTP error")?;
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    let body = resp.text().await.context("Could not read URL body")?;
    if content_type.contains("text/plain") || content_type.contains("application/json") || content_type.contains("text/markdown") {
        let title = url.to_string();
        return Ok((title, trim_to_chars(&body, MAX_CONTEXT_CHARS)));
    }
    let cleaned_html = strip_noisy_tags(&body);
    let title = extract_title(&body).unwrap_or_default();
    let text = html_to_markdown_text(&cleaned_html);
    let text = compact_text(&text);
    Ok((title, trim_to_chars(&text, MAX_CONTEXT_CHARS)))
}

fn html_to_markdown_text(html: &str) -> String {
    if let Ok(text) = html2text::config::plain().string_from_read(std::io::Cursor::new(html.as_bytes()), 100) {
        let t = text.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }

    let doc = Html::parse_document(html);
    let selector = Selector::parse("article, main, body").ok();
    let mut out = String::new();
    if let Some(sel) = selector {
        if let Some(root) = doc.select(&sel).next() {
            collect_text(root, &mut out);
        } else {
            out = doc.root_element().text().collect::<Vec<_>>().join(" ");
        }
    } else {
        out = doc.root_element().text().collect::<Vec<_>>().join(" ");
    }
    out
}

fn collect_text(element: scraper::ElementRef<'_>, out: &mut String) {
    for node in element.children() {
        if let Some(text) = node.value().as_text() {
            let t = text.trim();
            if !t.is_empty() {
                if !out.is_empty() && !out.ends_with(' ') && !out.ends_with('\n') {
                    out.push(' ');
                }
                out.push_str(t);
            }
        } else if let Some(el) = scraper::ElementRef::wrap(node) {
            let name = el.value().name();
            if matches!(name, "script" | "style" | "noscript" | "nav" | "footer" | "header" | "aside" | "svg" | "form") {
                continue;
            }
            let block = matches!(name, "p" | "div" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "tr" | "section" | "article" | "pre" | "br" | "blockquote");
            if block && !out.ends_with('\n') && !out.is_empty() {
                out.push('\n');
            }
            if name == "li" { out.push_str("- "); }
            collect_text(el, out);
            if block && !out.ends_with('\n') {
                out.push('\n');
            }
        }
    }
}

fn strip_noisy_tags(html: &str) -> String {
    let mut out = html.to_string();
    for tag in ["script", "style", "noscript", "nav", "footer", "header", "aside", "svg", "form", "iframe"] {
        out = remove_tag_block(&out, tag);
    }
    out
}

fn remove_tag_block(input: &str, tag: &str) -> String {
    let lower = input.to_lowercase();
    let open_pat = format!("<{}", tag);
    let close_pat = format!("</{}>", tag);
    let mut result = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let rest_lower = &lower[i..];
        if rest_lower.starts_with(&open_pat) {
            if let Some(pos) = rest_lower.find(&close_pat) {
                i += pos + close_pat.len();
                continue;
            } else if let Some(gt) = rest_lower.find('>') {
                i += gt + 1;
                continue;
            } else {
                break;
            }
        } else {
            let ch = input[i..].chars().next().unwrap();
            result.push(ch);
            i += ch.len_utf8();
        }
    }
    result
}

fn extract_title(html: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("title").ok()?;
    let el = doc.select(&sel).next()?;
    let t = clean_text(&el.text().collect::<Vec<_>>().join(" "));
    if t.is_empty() { None } else { Some(t) }
}

fn clean_text(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn compact_text(s: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut blank = false;
    for line in s.lines() {
        let trimmed = line.trim_end();
        if trimmed.trim().is_empty() {
            if !blank {
                out.push(String::new());
            }
            blank = true;
        } else {
            out.push(trimmed.to_string());
            blank = false;
        }
    }
    out.join("\n").trim().to_string()
}

#[derive(Debug, Clone, Serialize)]
pub struct ArbolHit {
    pub path: String,
    pub score: i32,
    pub snippet: String,
}

pub async fn tool_arbol(library_path: &str, query: &str) -> ToolResponse {
    let q = query.trim();
    if q.is_empty() {
        return ToolResponse { ok: false, tool: "arbol".into(), query: q.into(), context: String::new(), items: vec![], sources: vec![], error: Some("Empty query".into()) };
    }
    let base = expand_tilde(library_path);
    if !base.exists() {
        return ToolResponse {
            ok: false,
            tool: "arbol".into(),
            query: q.into(),
            context: String::new(),
            items: vec![],
            sources: vec![],
            error: Some(format!("Library path does not exist: {}", base.display())),
        };
    }
    match search_arbol(&base, q).await {
        Ok(hits) => {
            let mut sources = Vec::new();
            let mut items = Vec::new();
            for (i, hit) in hits.iter().enumerate() {
                let id = format!("S{}", i + 1);
                sources.push(EvidenceSource {
                    id: id.clone(),
                    title: hit.path.clone(),
                    url: format!("local://{}", hit.path),
                    domain: "local".into(),
                    snippet: format!("Local match (score {})", hit.score),
                    extract: hit.snippet.clone(),
                    kind: "local".into(),
                });
                items.push(WebResult {
                    title: hit.path.clone(),
                    url: format!("local://{}", hit.path),
                    snippet: hit.snippet.chars().take(220).collect(),
                });
            }
            let header = format!("LOCAL LIBRARY SEARCH ({}) for: {}", base.display(), q);
            let extra = if hits.is_empty() { "No relevant files found.".into() } else { format!("Found {} relevant snippet(s).", hits.len()) };
            let context = build_context(&header, &sources, &extra);
            ToolResponse {
                ok: true,
                tool: "arbol".into(),
                query: q.into(),
                context,
                items,
                sources,
                error: None,
            }
        }
        Err(e) => ToolResponse {
            ok: false,
            tool: "arbol".into(),
            query: q.into(),
            context: String::new(),
            items: vec![],
            sources: vec![],
            error: Some(format!("Error searching local library: {e}")),
        },
    }
}

async fn search_arbol(base: &PathBuf, query: &str) -> Result<Vec<ArbolHit>> {
    let base = base.clone();
    let query = query.to_string();
    tokio::task::spawn_blocking(move || search_arbol_blocking(&base, &query)).await?
}

fn search_arbol_blocking(base: &PathBuf, query: &str) -> Result<Vec<ArbolHit>> {
    let q_tokens: Vec<String> = tokenize_query(query);
    if q_tokens.is_empty() {
        return Ok(vec![]);
    }

    let mut candidates: Vec<(i32, PathBuf)> = Vec::new();
    for entry in WalkDir::new(base).follow_links(false).into_iter().filter_map(|e| e.ok()) {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path().to_path_buf();
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        if ext != "md" && ext != "txt" {
            continue;
        }
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        let rel = path.strip_prefix(base).unwrap_or(&path).to_string_lossy().to_lowercase();
        let mut score = 0i32;
        if name == "index.md" { score += 100; }
        for t in &q_tokens {
            if name.contains(t) { score += 20; }
            if rel.contains(t) { score += 10; }
        }
        let metadata = entry.metadata().ok();
        let len = metadata.as_ref().map(|m| m.len()).unwrap_or(0);
        if score > 0 || len <= 200_000 {
            if let Ok(content) = std::fs::read_to_string(&path) {
                let lower = content.to_lowercase();
                let mut content_hits = 0i32;
                for t in &q_tokens {
                    if lower.contains(t) { content_hits += 5; }
                }
                if name == "index.md" && content_hits > 0 { score += 50; }
                score += content_hits.min(50);
                if score > 0 {
                    candidates.push((score, path));
                }
            } else if score > 0 {
                candidates.push((score, path));
            }
        }
    }

    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    candidates.truncate(5);

    let mut hits = Vec::new();
    for (score, path) in candidates {
        let rel = path.strip_prefix(base).unwrap_or(&path).to_string_lossy().to_string();
        let snippet = extract_relevant_snippet(&path, &q_tokens).unwrap_or_else(|_| "(Could not read the file)".to_string());
        hits.push(ArbolHit { path: rel, score, snippet });
    }
    Ok(hits)
}

fn extract_relevant_snippet(path: &PathBuf, tokens: &[String]) -> Result<String> {
    let content = std::fs::read_to_string(path)?;
    let lines: Vec<&str> = content.lines().collect();
    if lines.is_empty() {
        return Ok(String::new());
    }
    let mut best_idx: usize = 0;
    let mut best_score: i32 = -1;
    for (i, line) in lines.iter().enumerate() {
        let lower = line.to_lowercase();
        let mut s = 0i32;
        for t in tokens {
            if lower.contains(t) { s += 1; }
        }
        if s > best_score {
            best_score = s;
            best_idx = i;
        }
    }
    let start = best_idx.saturating_sub(8);
    let end = (best_idx + 24).min(lines.len());
    let mut snippet = lines[start..end].join("\n");
    if snippet.trim().is_empty() {
        snippet = lines.iter().take(40).cloned().collect::<Vec<_>>().join("\n");
    }
    Ok(trim_to_chars(&compact_text(&snippet), 2200))
}


pub async fn tool_wikipedia(client: &reqwest::Client, query: &str) -> ToolResponse {
    let q = query.trim();
    if q.is_empty() {
        return ToolResponse { ok: false, tool: "wikipedia".into(), query: q.into(), context: String::new(), items: vec![], sources: vec![], error: Some("Empty query".into()) };
    }
    // Try Spanish then English
    let mut results = search_wikipedia(client, q, "es").await.unwrap_or_default();
    if results.is_empty() {
        results = search_wikipedia(client, q, "en").await.unwrap_or_default();
    }
    if results.is_empty() {
        // fallback to DDG site:wikipedia.org
        return tool_web(client, &format!("site:wikipedia.org {}", q)).await;
    }
    let mut sources = Vec::new();
    let mut items = Vec::new();
    for (i, (title, url, extract)) in results.iter().take(3).enumerate() {
        let id = format!("S{}", i + 1);
        let ex = pick_relevant_extract(extract, q, 1800);
        sources.push(EvidenceSource { id, title: title.clone(), url: url.clone(), domain: domain_of(url), snippet: ex.chars().take(220).collect(), extract: ex, kind: "wikipedia".into() });
        items.push(WebResult { title: title.clone(), url: url.clone(), snippet: extract.chars().take(220).collect() });
    }
    let header = format!("WIKIPEDIA RESEARCH for: {}", q);
    let context = build_context(&header, &sources, &format!("Consulted {} Wikipedia article(s).", sources.len()));
    ToolResponse { ok: true, tool: "wikipedia".into(), query: q.into(), context, items, sources, error: None }
}

async fn search_wikipedia(client: &reqwest::Client, query: &str, lang: &str) -> Result<Vec<(String, String, String)>> {
    let search_url = format!("https://{}.wikipedia.org/w/api.php?action=query&list=search&srsearch={}&utf8=1&format=json&srlimit=3", lang, urlencoding::encode(query));
    let resp = client.get(&search_url).header("User-Agent", "IChatty/0.1").send().await.context("Could not query Wikipedia")?;
    let v: serde_json::Value = resp.json().await.context("Invalid Wikipedia JSON")?;
    let mut out = Vec::new();
    if let Some(arr) = v.get("query").and_then(|q| q.get("search")).and_then(|s| s.as_array()) {
        for it in arr.iter().take(3) {
            let title = it.get("title").and_then(|x| x.as_str()).unwrap_or("").to_string();
            if title.is_empty() { continue; }
            let page_url = format!("https://{}.wikipedia.org/wiki/{}", lang, urlencoding::encode(&title.replace(' ', "_")));
            // fetch extract
            let extract_url = format!("https://{}.wikipedia.org/w/api.php?action=query&prop=extracts&explaintext=1&redirects=1&format=json&titles={}", lang, urlencoding::encode(&title));
            let mut extract = String::new();
            if let Ok(r) = client.get(&extract_url).header("User-Agent", "IChatty/0.1").send().await {
                if let Ok(ev) = r.json::<serde_json::Value>().await {
                    if let Some(pages) = ev.get("query").and_then(|q| q.get("pages")).and_then(|p| p.as_object()) {
                        for (_k, page) in pages.iter() {
                            extract = page.get("extract").and_then(|x| x.as_str()).unwrap_or("").to_string();
                            if !extract.is_empty() { break; }
                        }
                    }
                }
            }
            if extract.trim().is_empty() {
                extract = it.get("snippet").and_then(|x| x.as_str()).unwrap_or("").to_string();
                // strip html tags crudely
                extract = strip_html_tags_simple(&extract);
            }
            out.push((title, page_url, compact_text(&extract)));
        }
    }
    Ok(out)
}

fn strip_html_tags_simple(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

pub async fn tool_arxiv(client: &reqwest::Client, query: &str) -> ToolResponse {
    let q = query.trim();
    if q.is_empty() {
        return ToolResponse { ok: false, tool: "arxiv".into(), query: q.into(), context: String::new(), items: vec![], sources: vec![], error: Some("Empty query".into()) };
    }
    let url = format!("https://export.arxiv.org/api/query?search_query=all:{}&start=0&max_results=4", urlencoding::encode(q));
    let resp = match client.get(&url).header("User-Agent", "IChatty/0.1").send().await {
        Ok(r) => r,
        Err(e) => return ToolResponse { ok:false, tool:"arxiv".into(), query:q.into(), context:String::new(), items:vec![], sources:vec![], error: Some(format!("Could not query arXiv: {e}")) },
    };
    let body = resp.text().await.unwrap_or_default();
    let entries = parse_arxiv_entries(&body);
    if entries.is_empty() {
        return ToolResponse { ok:false, tool:"arxiv".into(), query:q.into(), context: String::new(), items:vec![], sources:vec![], error: Some("No results found on arXiv".into()) };
    }
    let mut sources = Vec::new();
    let mut items = Vec::new();
    for (i, (title, link, summary)) in entries.iter().take(4).enumerate() {
        let id = format!("S{}", i+1);
        let extract = pick_relevant_extract(summary, q, 1400);
        sources.push(EvidenceSource { id, title: title.clone(), url: link.clone(), domain: "arxiv.org".into(), snippet: summary.chars().take(220).collect(), extract, kind: "arxiv".into() });
        items.push(WebResult { title: title.clone(), url: link.clone(), snippet: summary.chars().take(220).collect() });
    }
    let header = format!("ARXIV RESEARCH for: {}", q);
    let context = build_context(&header, &sources, &format!("Found {} paper(s) on arXiv.", sources.len()));
    ToolResponse { ok:true, tool:"arxiv".into(), query:q.into(), context, items, sources, error: None }
}

fn parse_arxiv_entries(xml: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<entry>") {
        let end = match rest[start..].find("</entry>") { Some(e) => start + e + 8, None => break };
        let entry = &rest[start..end];
        let title = extract_xml_tag(entry, "title").replace('\n', " ");
        let title = clean_text(&title);
        let summary = extract_xml_tag(entry, "summary");
        let summary = clean_text(&summary);
        let mut link = extract_xml_attr(entry, "link", "href");
        if link.is_empty() {
            link = extract_xml_tag(entry, "id");
        }
        if !title.is_empty() && !link.is_empty() {
            out.push((title, link, summary));
        }
        rest = &rest[end..];
    }
    out
}

fn extract_xml_tag(s: &str, tag: &str) -> String {
    let open = format!("<{}>", tag);
    let close = format!("</{}>", tag);
    if let Some(a) = s.find(&open) {
        let b = a + open.len();
        if let Some(c) = s[b..].find(&close) {
            return s[b..b+c].trim().to_string();
        }
    }
    // handle tags with attributes
    let open2 = format!("<{}", tag);
    if let Some(a) = s.find(&open2) {
        if let Some(gt) = s[a..].find('>') {
            let b = a + gt + 1;
            if let Some(c) = s[b..].find(&close) {
                return s[b..b+c].trim().to_string();
            }
        }
    }
    String::new()
}

fn extract_xml_attr(s: &str, tag: &str, attr: &str) -> String {
    // find <tag ... attr="..." ...>
    let needle = format!("<{}", tag);
    let mut pos = 0;
    while let Some(a) = s[pos..].find(&needle) {
        let i = pos + a;
        if let Some(gt) = s[i..].find('>') {
            let chunk = &s[i..i+gt];
            let key = format!("{}=\"", attr);
            if let Some(k) = chunk.find(&key) {
                let start = k + key.len();
                if let Some(endq) = chunk[start..].find('"') {
                    let val = &chunk[start..start+endq];
                    // prefer alternate/html links
                    if tag == "link" {
                        if chunk.contains("rel=\"alternate\"") || !val.contains("api/") { return val.to_string(); }
                    } else {
                        return val.to_string();
                    }
                }
            }
            pos = i + gt + 1;
        } else { break; }
    }
    // fallback: first href
    let needle = format!("{}=\"", attr);
    if let Some(k) = s.find(&needle) {
        let start = k + needle.len();
        if let Some(endq) = s[start..].find('"') {
            return s[start..start+endq].to_string();
        }
    }
    String::new()
}
pub async fn tool_docs(client: &reqwest::Client, query: &str) -> ToolResponse {
    // Use DDG constrained to common docs domains
    let q = format!("site:docs.rs OR site:doc.rust-lang.org OR site:developer.mozilla.org OR site:docs.python.org {}", query);
    let mut res = tool_web(client, &q).await;
    res.tool = "docs".into();
    if res.ok {
        res.context = res.context.replace("WEB RESEARCH (DuckDuckGo + source reading)", "DOCS RESEARCH (search + source reading)");
        for s in &mut res.sources { s.kind = "docs".into(); }
    }
    res
}

pub async fn tool_multi(client: &reqwest::Client, library_path: &str, query: &str, sources: &[String]) -> ToolResponse {
    let q = query.trim();
    if q.is_empty() {
        return ToolResponse { ok:false, tool:"multi".into(), query:q.into(), context:String::new(), items:vec![], sources:vec![], error: Some("Empty query".into()) };
    }
    let srcs = if sources.is_empty() { vec!["web".to_string(), "wikipedia".to_string()] } else { sources.to_vec() };
    let results = futures::future::join_all(srcs.iter().map(|src| async move {
        let result = match src.as_str() {
            "web" => Some(tool_web(client, q).await),
            "github" => Some(tool_github(client, q).await),
            "wikipedia" => Some(tool_wikipedia(client, q).await),
            "arxiv" => Some(tool_arxiv(client, q).await),
            "docs" => Some(tool_docs(client, q).await),
            "arbol" => Some(tool_arbol(library_path, q).await),
            _ => None,
        };
        (src, result)
    })).await;

    let mut all_sources: Vec<EvidenceSource> = Vec::new();
    let mut all_items: Vec<WebResult> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    for (src, result) in results {
        let Some(r) = result else { continue };
        if r.ok {
            notes.push(format!("{}: {} source(s)", src, r.sources.len()));
            for mut s in r.sources {
                let next_id = format!("S{}", all_sources.len() + 1);
                s.id = next_id;
                all_sources.push(s);
                if all_sources.len() >= 8 { break; }
            }
            for it in r.items.into_iter().take(2) { all_items.push(it); }
        } else {
            notes.push(format!("{}: error ({})", src, r.error.unwrap_or_else(|| "unknown".into())));
        }
        if all_sources.len() >= 8 { break; }
    }

    let header = format!("MULTI-SOURCE RESEARCH for: {}", q);
    let extra = if notes.is_empty() { "No sources were queried.".into() } else { notes.join(" | ") };
    let context = build_context(&header, &all_sources, &extra);
    ToolResponse { ok: !all_sources.is_empty(), tool: "multi".into(), query: q.into(), context, items: all_items, sources: all_sources, error: None }
}

pub async fn tool_github(client: &reqwest::Client, query: &str) -> ToolResponse {
    let q = query.trim();
    if q.is_empty() {
        return ToolResponse { ok: false, tool: "github".into(), query: q.into(), context: String::new(), items: vec![], sources: vec![], error: Some("Empty query".into()) };
    }

    match search_github_repos(client, q).await {
        Ok(repos) => {
            let mut sources: Vec<EvidenceSource> = Vec::new();
            let mut items: Vec<WebResult> = Vec::new();
            for (i, repo) in repos.iter().take(4).enumerate() {
                let id = format!("S{}", i + 1);
                let mut extract = String::new();
                // fetch README raw for top 2
                if i < 2 {
                    if let Ok(readme) = fetch_github_readme(client, &repo.full_name).await {
                        extract = pick_relevant_extract(&readme, q, 1600);
                    }
                }
                if extract.is_empty() {
                    extract = repo.description.clone().unwrap_or_default();
                }
                let snippet = format!("⭐ {} · {} · {}", repo.stars, repo.language.clone().unwrap_or_else(|| "n/a".into()), repo.description.clone().unwrap_or_else(|| "no description".into()));
                let url = repo.html_url.clone();
                sources.push(EvidenceSource {
                    id,
                    title: format!("{} ({})", repo.full_name, repo.stars_star()),
                    url: url.clone(),
                    domain: "github.com".into(),
                    snippet: snippet.clone(),
                    extract,
                    kind: "github".into(),
                });
                items.push(WebResult { title: repo.full_name.clone(), url, snippet });
            }

            let header = format!("GITHUB RESEARCH (repos + README) for: {}", q);
            let extra = if sources.is_empty() { "No relevant repositories found.".into() } else { format!("Reviewed {} repository(ies).", sources.len()) };
            let context = build_context(&header, &sources, &extra);
            ToolResponse { ok: true, tool: "github".into(), query: q.into(), context, items, sources, error: None }
        }
        Err(e) => ToolResponse { ok: false, tool: "github".into(), query: q.into(), context: String::new(), items: vec![], sources: vec![], error: Some(format!("GitHub search error: {e}")) },
    }
}

#[derive(Debug, Clone)]
pub struct GithubRepo {
    pub full_name: String,
    pub html_url: String,
    pub description: Option<String>,
    pub stars: u64,
    pub language: Option<String>,
}

impl GithubRepo {
    fn stars_star(&self) -> String { format!("{}★", self.stars) }
}

pub async fn search_github_repos(client: &reqwest::Client, query: &str) -> Result<Vec<GithubRepo>> {
    let url = format!("https://api.github.com/search/repositories?q={}&sort=stars&order=desc&per_page=5", urlencoding::encode(query));
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "IChatty")
        .send()
        .await
        .context("Could not query GitHub")?;
    if !resp.status().is_success() {
        // Fallback: use web search constrained to github.com
        let web = search_duckduckgo(client, &format!("site:github.com {}", query), 5).await?;
        let mut out = Vec::new();
        for item in web {
            if !item.url.contains("github.com/") { continue; }
            let full_name = item.url.trim_start_matches("https://").trim_start_matches("http://")
                .trim_start_matches("github.com/")
                .trim_end_matches('/')
                .split('/')
                .take(2)
                .collect::<Vec<_>>()
                .join("/");
            if full_name.split('/').count() != 2 { continue; }
            out.push(GithubRepo {
                full_name,
                html_url: item.url,
                description: Some(item.snippet),
                stars: 0,
                language: None,
            });
            if out.len() >= 4 { break; }
        }
        if out.is_empty() {
            return Err(anyhow!("GitHub API error HTTP {}", resp.status()));
        }
        return Ok(out);
    }
    let v: serde_json::Value = resp.json().await.context("Invalid GitHub JSON response")?;
    let mut repos = Vec::new();
    if let Some(items) = v.get("items").and_then(|x| x.as_array()) {
        for it in items {
            let full_name = it.get("full_name").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let html_url = it.get("html_url").and_then(|x| x.as_str()).unwrap_or("").to_string();
            if full_name.is_empty() || html_url.is_empty() { continue; }
            repos.push(GithubRepo {
                full_name,
                html_url,
                description: it.get("description").and_then(|x| x.as_str()).map(|s| s.to_string()),
                stars: it.get("stargazers_count").and_then(|x| x.as_u64()).unwrap_or(0),
                language: it.get("language").and_then(|x| x.as_str()).map(|s| s.to_string()),
            });
        }
    }
    Ok(repos)
}

pub async fn fetch_github_readme(client: &reqwest::Client, full_name: &str) -> Result<String> {
    let candidates = [
        format!("https://raw.githubusercontent.com/{}/HEAD/README.md", full_name),
        format!("https://raw.githubusercontent.com/{}/HEAD/README.MD", full_name),
        format!("https://raw.githubusercontent.com/{}/HEAD/readme.md", full_name),
        format!("https://raw.githubusercontent.com/{}/HEAD/README.txt", full_name),
    ];
    for url in candidates {
        let resp = client.get(&url).header("User-Agent", "IChatty").send().await;
        if let Ok(r) = resp {
            if r.status().is_success() {
                let text = r.text().await.unwrap_or_default();
                if !text.trim().is_empty() {
                    return Ok(compact_text(&text));
                }
            }
        }
    }
    Err(anyhow!("README not found"))
}

const MAX_WORKSPACE_FILE_BYTES: u64 = 1_000_000;

fn workspace_relative_path(path: &str, allow_empty: bool) -> Result<PathBuf> {
    let path = Path::new(path);
    if path.as_os_str().is_empty() && allow_empty {
        return Ok(PathBuf::new());
    }
    if path.as_os_str().is_empty()
        || path.is_absolute()
        || path.components().any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(anyhow!("Use a relative path inside the workspace"));
    }
    Ok(path.to_path_buf())
}

fn canonical_workspace(root: &Path) -> Result<PathBuf> {
    let root = root.canonicalize().context("Workspace does not exist")?;
    if !root.is_dir() {
        return Err(anyhow!("Workspace path is not a directory"));
    }
    Ok(root)
}

fn resolve_workspace_path(root: &Path, relative: &Path, allow_root: bool) -> Result<PathBuf> {
    let root = canonical_workspace(root)?;
    if relative.as_os_str().is_empty() && allow_root {
        return Ok(root);
    }
    let candidate = root.join(relative);
    let resolved = candidate.canonicalize().context("Workspace path does not exist")?;
    if !resolved.starts_with(&root) {
        return Err(anyhow!("Workspace paths cannot escape the workspace"));
    }
    Ok(resolved)
}

pub fn workspace_list(root: &Path, path: &str) -> Result<Vec<String>> {
    let relative = workspace_relative_path(path, true)?;
    let directory = resolve_workspace_path(root, &relative, true)?;
    if !directory.is_dir() {
        return Err(anyhow!("Workspace path is not a directory"));
    }
    let root = canonical_workspace(root)?;
    let mut entries = Vec::new();
    for entry in WalkDir::new(directory).follow_links(false).max_depth(3).into_iter().filter_map(Result::ok) {
        if entry.path() == root {
            continue;
        }
        let relative = entry.path().strip_prefix(&root)?.to_string_lossy();
        let display = if entry.file_type().is_dir() {
            format!("{relative}/")
        } else {
            relative.into_owned()
        };
        entries.push(display);
        if entries.len() >= 200 {
            break;
        }
    }
    entries.sort();
    Ok(entries)
}

pub fn workspace_read(root: &Path, path: &str) -> Result<String> {
    let relative = workspace_relative_path(path, false)?;
    let file = resolve_workspace_path(root, &relative, false)?;
    if !file.is_file() {
        return Err(anyhow!("Workspace path is not a file"));
    }
    let metadata = fs::metadata(&file)?;
    if metadata.len() > MAX_WORKSPACE_FILE_BYTES {
        return Err(anyhow!("Workspace files must be smaller than 1 MB"));
    }
    fs::read_to_string(file).context("Workspace file is not valid UTF-8 or could not be read")
}

pub fn workspace_write(root: &Path, path: &str, content: &str) -> Result<()> {
    if content.len() as u64 > MAX_WORKSPACE_FILE_BYTES {
        return Err(anyhow!("Workspace files must be smaller than 1 MB"));
    }
    let relative = workspace_relative_path(path, false)?;
    let root = canonical_workspace(root)?;
    let destination = root.join(relative);
    let relative_parent = Path::new(path).parent().ok_or_else(|| anyhow!("Invalid workspace path"))?;
    let mut parent = root.clone();
    for component in relative_parent.components() {
        let Component::Normal(name) = component else { continue };
        parent.push(name);
        match fs::symlink_metadata(&parent) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                return Err(anyhow!("Workspace parent paths must be real directories"));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => fs::create_dir(&parent)?,
            Err(error) => return Err(error.into()),
        }
    }
    let canonical_parent = parent.canonicalize()?;
    if !canonical_parent.starts_with(&root) {
        return Err(anyhow!("Workspace paths cannot escape the workspace"));
    }
    match fs::symlink_metadata(&destination) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(anyhow!("Workspace path must be a regular file, not a symbolic link"));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    fs::write(destination, content)?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CmdPlan {
    pub command: String,
    pub shell: String,
    pub note: String,
}

pub fn plan_cmd(command: &str) -> CmdPlan {
    CmdPlan {
        command: command.trim().to_string(),
        shell: "bash -lc".to_string(),
        note: "Review before running: this executes locally with the chat workspace as its working directory, but shell commands may still access files outside it.".to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CmdExecResult {
    pub ok: bool,
    pub command: String,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
}

pub async fn exec_cmd(command: &str, cwd: Option<&std::path::Path>) -> CmdExecResult {
    let command = command.trim().to_string();
    if command.is_empty() {
        return CmdExecResult {
            ok: false,
            command,
            stdout: String::new(),
            stderr: "Command is empty".into(),
            exit_code: None,
        };
    }
    let Some(cwd) = cwd else {
        return CmdExecResult {
            ok: false,
            command,
            stdout: String::new(),
            stderr: "Create a workspace with /create before running commands.".into(),
            exit_code: None,
        };
    };
    // Safety guardrails: timeout + bounded output. Execution is still local and should only be
    // triggered after explicit user confirmation in the UI.
    let mut cmd = Command::new("bash");
    cmd.arg("-lc")
        .arg(&command)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd.current_dir(cwd);
    let fut = cmd.output();
    let result = tokio::time::timeout(std::time::Duration::from_secs(30), fut).await;

    match result {
        Ok(Ok(out)) => {
            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            CmdExecResult {
                ok: out.status.success(),
                command,
                stdout: trim_to_chars(&compact_text(&stdout), 8000),
                stderr: trim_to_chars(&compact_text(&stderr), 8000),
                exit_code: out.status.code(),
            }
        }

        Ok(Err(e)) => CmdExecResult {
            ok: false,
            command,
            stdout: String::new(),
            stderr: format!("Failed to run command: {e}"),
            exit_code: None,
        },
        Err(_) => CmdExecResult {
            ok: false,
            command,
            stdout: String::new(),
            stderr: "Command timed out after 30s and was terminated".into(),
            exit_code: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_directory(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("ichatty-{label}-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn workspace_files_can_be_written_read_and_listed() {
        let root = test_directory("workspace");
        fs::create_dir_all(&root).unwrap();

        workspace_write(&root, "src/main.rs", "fn main() {}\n").unwrap();

        assert_eq!(workspace_read(&root, "src/main.rs").unwrap(), "fn main() {}\n");
        assert!(workspace_list(&root, "").unwrap().contains(&"src/main.rs".to_string()));
        assert!(workspace_write(&root, "../outside.txt", "no").is_err());
        assert!(workspace_read(&root, "../outside.txt").is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn workspace_write_does_not_follow_symlinked_directories() {
        use std::os::unix::fs::symlink;

        let root = test_directory("workspace-link");
        let outside = test_directory("workspace-outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        symlink(&outside, root.join("linked")).unwrap();

        assert!(workspace_write(&root, "linked/new.txt", "no").is_err());
        assert!(!outside.join("new.txt").exists());

        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }
}
