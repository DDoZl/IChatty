(() => {
  const $ = (id) => document.getElementById(id);

  const state = {
    config: null,
    conversations: [],
    activeId: null,
    messages: [],
    think: false,
    generating: false,
    abortController: null,
    sessionTokens: { prompt: 0, completion: 0, total: 0, cached: null },
    healthTimer: null,
    searchMode: 'auto',
    lastModel: '-',
  };

  // ---------- Utilities ----------
  function esc(s) {
    return String(s ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');
  }

  function uid() {
    return Math.random().toString(36).slice(2) + Date.now().toString(36);
  }

  function nowSec() { return Math.floor(Date.now() / 1000); }

  function scrollToBottom() {
    const chat = $('chat');
    chat.scrollTop = chat.scrollHeight;
  }

  function setStatus(text, kind='') { const el=$('statusLine'); el.textContent = text; el.className = 'muted small' + (kind ? ' status-' + kind : ''); }

  // Friendly English names for backend tool identifiers
  const TOOL_LABELS = {
    web: 'Web search', web_search: 'Web search',
    gh: 'GitHub', github: 'GitHub', github_search: 'GitHub search',
    wiki: 'Wikipedia', wikipedia: 'Wikipedia',
    arxiv: 'arXiv', arxiv_search: 'arXiv search',
    docs: 'Docs', docs_search: 'Docs search',
    url: 'Web page', read_url: 'Web page',
    arbol: 'Local library', search_arbol: 'Local library',
    multi: 'Multi-source', multi_search: 'Multi-source',
    cmd: 'Command', propose_cmd: 'Command',
  };

  function toolLabel(name) {
    const key = String(name || '').toLowerCase();
    return TOOL_LABELS[key] || String(name || 'Tool');
  }


  function autoGrow() {
    const el = $('prompt');
    el.style.height = 'auto';
    el.style.height = Math.min(el.scrollHeight, 220) + 'px';
  }

  function activeConversation() {
    return state.conversations.find(c => c.id === state.activeId) || null;
  }

  function saveSessionTokensToUI() {
    $('statPrompt').textContent = String(state.sessionTokens.prompt || 0);
    $('statCompletion').textContent = String(state.sessionTokens.completion || 0);
    $('statTotal').textContent = String(state.sessionTokens.total || 0);
    $('statCached').textContent = state.sessionTokens.cached == null ? '-' : String(state.sessionTokens.cached);
  }

  function updateTokenStats(usage) {
    if (!usage) return;
    const prompt = Number(usage.prompt_tokens || usage.input_tokens || 0);
    const completion = Number(usage.completion_tokens || usage.output_tokens || 0);
    const total = Number(usage.total_tokens || (prompt + completion) || 0);
    // cached tokens can appear in different shapes
    let cached = null;
    if (usage.prompt_tokens_details && usage.prompt_tokens_details.cached_tokens != null) {
      cached = Number(usage.prompt_tokens_details.cached_tokens);
    } else if (usage.cached_tokens != null) {
      cached = Number(usage.cached_tokens);
    }
    state.sessionTokens.prompt += prompt;
    state.sessionTokens.completion += completion;
    state.sessionTokens.total += total;
    if (cached != null) state.sessionTokens.cached = (state.sessionTokens.cached || 0) + cached;
    saveSessionTokensToUI();
  }

  // ---------- Minimal Markdown renderer (offline) ----------
  function renderMarkdown(text) {
    const codeBlocks = [];
    let s = String(text ?? '').replace(/\r\n/g, '\n');

    // Extract fenced code blocks first
    s = s.replace(/```([a-zA-Z0-9_\-+]*)\n([\s\S]*?)```/g, (_, lang, code) => {
      const idx = codeBlocks.length;
      codeBlocks.push({ lang: (lang || '').trim(), code: code.replace(/\n$/, '') });
      return `\n@@CODEBLOCK_${idx}@@\n`;
    });

    // Escape HTML
    s = esc(s);

    // Inline code
    s = s.replace(/`([^`\n]+)`/g, (_, c) => `<code>${c}</code>`);

    // Headings
    s = s.replace(/^#### (.*)$/gm, '<h4>$1</h4>');
    s = s.replace(/^### (.*)$/gm, '<h3>$1</h3>');
    s = s.replace(/^## (.*)$/gm, '<h2>$1</h2>');
    s = s.replace(/^# (.*)$/gm, '<h1>$1</h1>');

    // Blockquotes
    s = s.replace(/(^&gt; ?.*(?:\n&gt; ?.*)*)/gm, (block) => {
      const inner = block.split('\n').map(l => l.replace(/^&gt; ?/, '')).join('<br>');
      return `<blockquote>${inner}</blockquote>`;
    });

    // Links [text](url)
    s = s.replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, '<a href="$2" target="_blank" rel="noopener noreferrer">$1</a>');

    // Bold / italic
    s = s.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
    s = s.replace(/(^|[^\*])\*([^*\n]+)\*(?!\*)/g, '$1<em>$2</em>');

    // Lists
    s = s.replace(/((?:^(?:- |\* |\d+\. ).*(?:\n|$))+)/gm, (block) => {
      const lines = block.trim().split('\n');
      const isOrdered = /^\d+\. /.test(lines[0]);
      const items = lines.map(l => l.replace(/^(?:- |\* |\d+\. )/, '').trim()).filter(Boolean);
      const tag = isOrdered ? 'ol' : 'ul';
      return `<${tag}>${items.map(it => `<li>${it}</li>`).join('')}</${tag}>`;
    });

    // Paragraphs / line breaks
    const parts = s.split(/\n{2,}/).map(p => p.trim()).filter(Boolean);
    s = parts.map(p => {
      if (/^@@CODEBLOCK_\d+@@$/.test(p)) return p;
      if (/^<(h\d|ul|ol|blockquote|pre|div)/.test(p)) return p;
      return `<p>${p.replace(/\n/g, '<br>')}</p>`;
    }).join('\n');

    // Restore code blocks
    s = s.replace(/@@CODEBLOCK_(\d+)@@/g, (_, i) => {
      const b = codeBlocks[Number(i)];
      const lang = b.lang ? esc(b.lang) : 'text';
      const code = esc(b.code);
      return `<div class="code-block" data-code="${encodeURIComponent(b.code)}">` +
        `<div class="code-head"><span class="code-lang">${lang}</span>` +
        `<button class="copy-btn" onclick="window.ps4CopyCode(this)">Copy code</button></div>` +
        `<pre><code>${code}</code></pre></div>`;
    });

    return s;
  }

  window.ps4CopyCode = async (btn) => {
    try {
      const wrap = btn.closest('.code-block');
      const code = decodeURIComponent(wrap.getAttribute('data-code') || '');
      await navigator.clipboard.writeText(code);
      const old = btn.textContent;
      btn.textContent = 'Copied';
      btn.classList.add('copied');
      setTimeout(() => { btn.textContent = old; btn.classList.remove('copied'); }, 1200);
    } catch (e) {
      btn.textContent = 'Error';
      setTimeout(() => { btn.textContent = 'Copy code'; }, 1200);
    }
  };

  // ---------- API ----------
  async function api(path, opts = {}) {
    const res = await fetch(path, {
      headers: { 'Content-Type': 'application/json', ...(opts.headers || {}) },
      ...opts,
    });
    const ct = res.headers.get('content-type') || '';
    if (ct.includes('application/json')) {
      const data = await res.json();
      if (!res.ok) throw new Error(data.error || JSON.stringify(data));
      return data;
    }
    const text = await res.text();
    if (!res.ok) throw new Error(text || res.statusText);
    return text;
  }

  // ---------- Config / Health ----------
  async function loadConfig() {
    const data = await api('/api/config');
    state.config = data.config;
    state.activeId = data.active_conversation_id || state.activeId;
    $('ps4Url').value = state.config.ps4_url || '';
    $('libraryPath').value = state.config.library_path || '';
    state.searchMode = state.config.search_mode || 'auto';
    const sm = $('searchMode'); if (sm) sm.value = state.searchMode;
    renderProfiles();
  }

  function renderProfiles() {
    const sel = $('profileSelect');
    sel.innerHTML = '';
    const profiles = (state.config && state.config.system_profiles) || [];
    for (const p of profiles) {
      const opt = document.createElement('option');
      opt.value = p.name;
      opt.textContent = p.name;
      sel.appendChild(opt);
    }
    if (state.config && state.config.system_profile) {
      sel.value = state.config.system_profile;
    }
    syncProfileEditor();
  }

  function syncProfileEditor() {
    if (!state.config) return;
    const profiles = state.config.system_profiles || [];
    const name = state.config.system_profile || (profiles[0] && profiles[0].name) || '';
    const p = profiles.find(x => x.name === name) || profiles[0];
    if (!p) return;
    const nameEl = $('profileName');
    const promptEl = $('profilePrompt');
    if (nameEl) nameEl.value = p.name || '';
    if (promptEl) promptEl.value = p.prompt || '';
  }

  async function saveConfig(patch) {
    const data = await api('/api/config', { method: 'POST', body: JSON.stringify(patch) });
    state.config = data.config;
    renderProfiles();
    return data;
  }

  async function refreshHealth() {
    try {
      const h = await api('/api/health');
      const dot = $('healthDot');
      dot.className = 'dot ' + (h.status || 'offline');
      const label = h.status === 'ready' ? 'Ready'
        : h.status === 'busy' ? 'Busy'
        : h.status === 'offline' ? 'Offline'
        : 'Error';
      let extra = '';
      if (h.latency_ms != null && h.ok) extra = ` · ${h.latency_ms}ms`;
      $('healthText').textContent = label + extra;
      $('healthBadge').title = h.error ? `${label}: ${h.error}` : `PS4 ${label}`;
      if (h.model) {
        state.lastModel = h.model;
        const m = $('modelName'); if (m) m.textContent = h.model;
      }
    } catch (e) {
      $('healthDot').className = 'dot offline';
      $('healthText').textContent = 'Offline';
      $('healthBadge').title = String(e.message || e);
    }
  }

  // ---------- History ----------
  async function loadHistory() {
    const data = await api('/api/history');
    state.conversations = data.items || [];
    if (data.active_conversation_id) state.activeId = data.active_conversation_id;
    renderHistory();
  }

  function renderHistory() {
    const list = $('historyList');
    list.innerHTML = '';
    if (!state.conversations.length) {
      const empty = document.createElement('div');
      empty.className = 'muted small';
      empty.style.padding = '8px 4px';
      empty.textContent = 'No conversations yet.';
      list.appendChild(empty);
      return;
    }
    for (const c of state.conversations) {
      const item = document.createElement('div');
      item.className = 'history-item' + (c.id === state.activeId ? ' active' : '');
      item.title = c.title || 'Chat';

      const title = document.createElement('div');
      title.className = 'history-title';
      title.textContent = c.title || 'New chat';
      title.onclick = () => openConversation(c.id);

      const del = document.createElement('button');
      del.className = 'history-del';
      del.textContent = '✕';
      del.title = 'Delete';
      del.onclick = async (ev) => {
        ev.stopPropagation();
        await api(`/api/history/${encodeURIComponent(c.id)}`, { method: 'DELETE' });
        if (state.activeId === c.id) {
          state.activeId = null;
          state.messages = [];
          renderMessages();
        }
        await loadHistory();
        if (!state.activeId && state.conversations.length) {
          await openConversation(state.conversations[0].id);
        } else if (!state.conversations.length) {
          await createNewChat();
        }
      };

      item.appendChild(title);
      item.appendChild(del);
      list.appendChild(item);
    }
  }

  async function openConversation(id) {
    const data = await api(`/api/history/${encodeURIComponent(id)}`);
    const conv = data.conversation;
    state.activeId = conv.id;
    state.messages = (conv.messages || []).map(m => ({
      role: m.role,
      content: m.content || '',
      reasoning: m.reasoning || '',
      tool_context: m.tool_context || null,
      toolInfo: m.toolInfo || null,
      investigation: m.investigation || null,
    }));
    renderHistory();
    renderMessages();
  }

  async function persistActiveConversation() {
    if (!state.activeId) return;
    const title = deriveTitle(state.messages);
    const conv = {
      id: state.activeId,
      title,
      created_at: activeConversation()?.created_at || nowSec(),
      updated_at: nowSec(),
      messages: state.messages.map(m => ({
        role: m.role,
        content: m.content || '',
        reasoning: m.reasoning || null,
        tool_context: m.tool_context || null,
        toolInfo: m.toolInfo || null,
        investigation: m.investigation || null,
        cmdPlan: m.cmdPlan || null,
      })),
    };
    try {
      await api('/api/history', { method: 'POST', body: JSON.stringify({ conversation: conv }) });
      // update local list entry
      const idx = state.conversations.findIndex(c => c.id === conv.id);
      const summary = { id: conv.id, title: conv.title, created_at: conv.created_at, updated_at: conv.updated_at, message_count: conv.messages.length };
      if (idx >= 0) state.conversations[idx] = summary; else state.conversations.unshift(summary);
      state.conversations.sort((a,b) => (b.updated_at||0)-(a.updated_at||0));
      renderHistory();
    } catch (e) {
      console.error('save history failed', e);
    }
  }

  function deriveTitle(messages) {
    const first = messages.find(m => m.role === 'user' && m.content && m.content.trim());
    if (!first) return 'New chat';
    let t = first.content.trim().replace(/\s+/g, ' ');
    if (t.startsWith('/web ')) t = 'Web: ' + t.slice(5);
    else if (t.startsWith('/gh ')) t = 'GitHub: ' + t.slice(4);
    else if (t.startsWith('/wiki ')) t = 'Wiki: ' + t.slice(6);
    else if (t.startsWith('/arxiv ')) t = 'arXiv: ' + t.slice(7);
    else if (t.startsWith('/docs ')) t = 'Docs: ' + t.slice(6);
    else if (t.startsWith('/multi ')) t = 'Multi: ' + t.slice(7);
    else if (t.startsWith('/url ')) t = 'URL: ' + t.slice(5);
    else if (t.startsWith('/arbol ')) t = 'Library: ' + t.slice(7);
    else if (t.startsWith('/cmd ')) t = 'Cmd: ' + t.slice(5);
    return t.length > 60 ? t.slice(0, 57) + '...' : t;
  }

  async function createNewChat() {
    const data = await api('/api/new_chat', { method: 'POST' });
    const conv = data.conversation;
    state.activeId = conv.id;
    state.messages = [];
    await loadHistory();
    state.activeId = conv.id;
    renderHistory();
    renderMessages();
    $('prompt').focus();
  }
  // ---------- Rendering ----------
  function renderMessages() {
    const wrap = $('messages');
    wrap.innerHTML = '';

    if (!state.messages.length) {
      wrap.innerHTML = `
        <div class="empty-state" id="emptyState">
          <div class="empty-icon">◆</div>
          <h1>ps4-ai</h1>
          <p>Local assistant connected to your PS4 with Garlic LLM. Fast, private, and equipped with tools.</p>
          <div class="quick-cards">
            <button class="quick-card" data-prompt="/web new Rust 1.80">/web search the web</button>
            <button class="quick-card" data-prompt="/gh rust axum sse example">/gh search GitHub</button>
            <button class="quick-card" data-prompt="/wiki Python programming language">/wiki Wikipedia</button>
            <button class="quick-card" data-prompt="/multi latest RAG techniques for local LLMs">/multi research across multiple sources</button>
          </div>
        </div>`;
      wrap.querySelectorAll('[data-prompt]').forEach(btn => {
        btn.addEventListener('click', () => {
          $('prompt').value = btn.getAttribute('data-prompt') || '';
          autoGrow();
          $('prompt').focus();
        });
      });
      return;
    }

    for (let i = 0; i < state.messages.length; i++) {
      const m = state.messages[i];
      wrap.appendChild(renderMessage(m, i));
    }
    scrollToBottom();
  }

  function renderMessage(m, idx) {
    const el = document.createElement('div');
    el.className = `msg ${m.role === 'user' ? 'user' : m.role === 'system' ? 'system assistant' : 'assistant'}`;
    el.dataset.idx = String(idx);

    const meta = document.createElement('div');
    meta.className = 'msg-meta';
    meta.textContent = m.role === 'user' ? 'You' : (m.role === 'system' ? 'System' : 'ps4-ai');
    el.appendChild(meta);

    if (m.role === 'assistant' && m.reasoning) {
      const details = document.createElement('details');
      details.className = 'reasoning';
      if (m.reasoningOpen) details.open = true;
      const summary = document.createElement('summary');
      summary.textContent = 'Reasoning';
      const body = document.createElement('div');
      body.className = 'reasoning-body';
      body.textContent = m.reasoning;
      details.appendChild(summary);
      details.appendChild(body);
      details.addEventListener('toggle', () => { m.reasoningOpen = details.open; });
      el.appendChild(details);
    }

    const bubble = document.createElement('div');
    bubble.className = 'bubble';
    if (m.role === 'user') {
      bubble.textContent = m.content || '';
    } else {
      bubble.innerHTML = renderMarkdown(m.content || '');
    }
    el.appendChild(bubble);

    if (m.cmdPlan) {
      el.appendChild(renderCmdPlanCard(m.cmdPlan, idx));
    }

    if (m.investigation) {
      el.appendChild(renderInvestigationCard(m.investigation));
    }

    if (m.toolInfo && m.toolInfo.sources && m.toolInfo.sources.length) {
      const srcCard = document.createElement('div');
      srcCard.className = 'tool-card';
      const sources = m.toolInfo.sources || [];
      srcCard.innerHTML = `<div class="tool-title">Verified sources (${sources.length})</div>` +
        sources.map(s => {
          const safeUrl = esc(s.url || '');
          const link = s.url && s.url.startsWith('http')
            ? `<a href="${safeUrl}" target="_blank" rel="noopener noreferrer">${safeUrl}</a>`
            : `<span class="muted">${safeUrl}</span>`;
          return `<div class="source-item"><div class="source-id">[${esc(s.id||'S')}]</div><div class="source-body"><div class="source-title">${esc(s.title||'Source')}</div><div class="source-url">${link}</div><div class="source-snippet">${esc((s.snippet||'').slice(0,180))}</div></div></div>`;
        }).join('');
      el.appendChild(srcCard);
    } else if (m.toolInfo) {
      const card = document.createElement('div');
      card.className = 'tool-card';
      card.innerHTML = `<div class="tool-title">Tool: ${esc(m.toolInfo.tool || 'tool')}</div>` +
        `<div class="tool-meta">${esc(m.toolInfo.query || '')}</div>` +
        (m.toolInfo.error ? `<div class="tool-meta" style="color:#f28b82">${esc(m.toolInfo.error)}</div>` : '') +
        (m.toolInfo.items && m.toolInfo.items.length ? `<div class="tool-meta">${m.toolInfo.items.length} result(s)</div>` : '');
      el.appendChild(card);
    }

    return el;
  }

  function renderCmdPlanCard(plan, idx) {
    const card = document.createElement('div');
    card.className = 'tool-card';
    card.innerHTML = `
      <div class="tool-title">Proposed command</div>
      <div class="tool-meta">${esc(plan.note || 'Review the command before executing.')}</div>
      <pre><code>${esc(plan.command || '')}</code></pre>
      <div class="tool-actions">
        <button class="btn btn-small" data-action="exec-cmd" data-idx="${idx}">Execute</button>
        <button class="btn btn-small btn-danger" data-action="cancel-cmd" data-idx="${idx}">Cancel</button>
      </div>
    `;
    card.querySelector('[data-action="exec-cmd"]').onclick = () => executePlannedCommand(idx);
    card.querySelector('[data-action="cancel-cmd"]').onclick = () => cancelPlannedCommand(idx);
    return card;
  }

  function renderInvestigationCard(inv) {
    const card = document.createElement('div');
    card.className = 'tool-card investigation-card';
    const kindLabel = inv.kind === 'github' ? 'GitHub' : inv.kind === 'web' ? 'Web' : inv.kind === 'url' ? 'URL' : 'Tree';
    const steps = (inv.steps || []).slice(-8);
    const sources = inv.sources || [];
    const items = inv.items || [];
    const statusIcon = inv.done ? '✓' : '●';
    const statusClass = inv.done ? 'ok' : 'live';
    card.innerHTML = `
      <div class="tool-title">Research ${esc(kindLabel)}</div>
      <div class="investigation-status ${statusClass}"><span class="pulse"></span><span>${esc(inv.status || 'Working...')}</span></div>
      <div class="tool-meta">Query: ${esc(inv.query || '')}</div>
      ${steps.length ? `<div class="investigation-steps">${steps.map(s => `
        <div class="investigation-step">
          <span class="step-dot"></span>
          <div class="step-body">
            <div class="step-msg">${esc(s.message || '')}</div>
            ${s.url ? `<a class="step-url" href="${esc(s.url)}" target="_blank" rel="noopener noreferrer">${esc(s.url)}</a>` : ''}
          </div>
        </div>`).join('')}</div>` : ''}
      ${items.length ? `<div class="investigation-items">${items.map((it, i) => `
        <div class="investigation-item">
          <span class="investigation-rank">${i+1}</span>
          <div class="investigation-item-body">
            <div class="investigation-item-title">${esc(it.title || it.url || '')}</div>
            ${it.url ? `<a class="step-url" href="${esc(it.url)}" target="_blank" rel="noopener noreferrer">${esc(it.url)}</a>` : ''}
            ${it.snippet ? `<div class="source-snippet">${esc(it.snippet)}</div>` : ''}
          </div>
        </div>`).join('')}</div>` : ''}
      ${sources.length ? `<div class="investigation-sources"><div class="tool-meta">Sources read (${sources.length})</div>${sources.map(s => `
        <div class="source-pill"><strong>[${esc(s.id||'S')}]</strong> ${esc(s.domain || s.kind || '')} — ${esc(s.title || '')}</div>`).join('')}</div>` : ''}
    `;
    return card;
  }

  function updateLastAssistantInDOM() {
    // Re-render only last assistant for streaming performance
    const idx = state.messages.length - 1;
    const m = state.messages[idx];
    if (!m || m.role !== 'assistant') { renderMessages(); return; }
    const wrap = $('messages');
    let el = wrap.querySelector(`.msg[data-idx="${idx}"]`);
    if (!el) { renderMessages(); return; }
    // Update reasoning
    let details = el.querySelector('.reasoning');
    if (m.reasoning) {
      if (!details) {
        details = document.createElement('details');
        details.className = 'reasoning';
        details.open = !!m.reasoningOpen;
        details.innerHTML = `<summary>Reasoning</summary><div class="reasoning-body"></div>`;
        details.addEventListener('toggle', () => { m.reasoningOpen = details.open; });
        const meta = el.querySelector('.msg-meta');
        meta.insertAdjacentElement('afterend', details);
      }
      details.querySelector('.reasoning-body').textContent = m.reasoning;
      if (m.reasoningStreaming) details.open = true;
    }
    const bubble = el.querySelector('.bubble');
    bubble.innerHTML = renderMarkdown(m.content || (m.reasoningStreaming ? '' : ''));
    // refresh investigation card if present
    const oldInv = el.querySelector('.investigation-card');
    if (m.investigation) {
      const newInv = renderInvestigationCard(m.investigation);
      if (oldInv) oldInv.replaceWith(newInv);
      else el.appendChild(newInv);
    }
    scrollToBottom();
  }

  // ---------- Slash command local execution ----------
  function parseSlash(text) {
    const t = text.trim();
    const m = t.match(/^\/(web|url|arbol|cmd|gh|wiki|arxiv|docs|multi)\b\s*([\s\S]*)$/);
    if (!m) return null;
    return { cmd: m[1], arg: (m[2] || '').trim() };
  }


  async function executePlannedCommand(msgIdx) {
    const m = state.messages[msgIdx];
    if (!m || !m.cmdPlan || m.cmdPlan.executed) return;
    m.cmdPlan.executed = true;
    renderMessages();
    setStatus('Executing command...');
    try {
      const res = await api('/api/tools/cmd/exec', { method: 'POST', body: JSON.stringify({ command: m.cmdPlan.command }) });
      const out = [
        `Command: ${res.command}`,
        `Exit code: ${res.exit_code == null ? 'N/A' : res.exit_code}`,
        '',
        'STDOUT:',
        res.stdout || '(empty)',
        '',
        'STDERR:',
        res.stderr || '(empty)',
      ].join('\n');

      // Add a user message with result and ask model to analyze by sending to PS4
      state.messages.push({ role: 'user', content: `[Local command result]\n${out}\n\nAnalyze this result briefly.` });
      renderMessages();
      await persistActiveConversation();
      await sendToModel(false); // send current messages (includes result) to model
    } catch (e) {
      state.messages.push({ role: 'assistant', content: `Error executing command: ${e.message || e}` });
      renderMessages();
      await persistActiveConversation();
    } finally {
      setStatus('Ready');
    }
  }

  function cancelPlannedCommand(msgIdx) {
    const m = state.messages[msgIdx];
    if (!m || !m.cmdPlan) return;
    m.cmdPlan.cancelled = true;
    m.cmdPlan.note = 'Command cancelled by the user.';
    renderMessages();
    persistActiveConversation();
  }

  // ---------- Send / Stream ----------
  function setGenerating(v) {
    state.generating = v;
    const btn = $('sendBtn');
    if (v) {
      btn.textContent = 'Detener';
      btn.classList.add('stop');
    } else {
      btn.textContent = 'Enviar';
      btn.classList.remove('stop');
    }
  }

  async function onSendClick() {
    if (state.generating) {
      // Stop: abort fetch
      if (state.abortController) state.abortController.abort();
      return;
    }
    const text = $('prompt').value.trim();
    // If in auto mode and not a slash command, but searchMode forces a specific mode, run investigation then ask model
    const slash = parseSlash(text);
    if (!slash && state.searchMode && state.searchMode !== 'auto') {
      $('prompt').value = '';
      autoGrow();
      state.messages.push({ role: 'user', content: text });
      renderMessages();
      setGenerating(true);
      const kind = state.searchMode;
      const invMsg = { role: 'assistant', content: '', investigation: { kind, query: text, status: 'Starting...', steps: [], sources: [], items: [] } };
      state.messages.push(invMsg);
      renderMessages();
      let toolRes = null;
      try {
        toolRes = await runInvestigationUI(kind === 'auto' ? 'web' : kind, text, invMsg);
        invMsg.content = toolRes && toolRes.ok ? `Research (${kind}) completed (${(toolRes.sources||[]).length} source(s)).` : `Research (${kind}) has insufficient evidence.`;
        invMsg.toolInfo = toolRes;
        renderMessages();
      } catch (e) {
        invMsg.content = `Research error (${kind}): ${e.message || e}`;
        renderMessages();
        setGenerating(false);
        setStatus('Ready');
        await persistActiveConversation();
        return;
      }
      if (toolRes && toolRes.ok && toolRes.context) {
        const lastUserIdx = findLastIndex(state.messages, m => m.role === 'user');
        const prev = state.messages[lastUserIdx].content;
        const enriched = `${text}\n\n[TOOL CONTEXT]\n${toolRes.context}\n\n[INSTRUCTIONS]\nAnswer using ONLY the context above when relevant. Cite sources as [S1], [S2]. If evidence is missing, reply exactly: "Not found in reviewed sources" and explain what was missing. Do not invent links.`;
        state.messages[lastUserIdx].content = enriched;
        await sendToModel(true);
        if (state.messages[lastUserIdx]) state.messages[lastUserIdx].content = prev;
        await persistActiveConversation();
        return;
      }
      setGenerating(false);
      setStatus('Ready');
      await persistActiveConversation();
      return;
    }
    await sendMessage();
  }

  async function sendMessage() {
    const input = $('prompt');
    const text = input.value.trim();
    if (!text || state.generating) return;

    input.value = '';
    autoGrow();

    // Add user message
    state.messages.push({ role: 'user', content: text });
    renderMessages();

    // Local slash tools: /web /url /arbol /cmd
    const slash = parseSlash(text);
    if (slash) {
      if (slash.cmd === 'cmd') {
        // Show plan card directly (no PS4 call needed)
        try {
          const planRes = await api('/api/tools/cmd/plan', { method: 'POST', body: JSON.stringify({ command: slash.arg }) });
          state.messages.push({ role: 'assistant', content: 'I prepared a command. Confirm it before running it.', cmdPlan: planRes });
          renderMessages();
          await persistActiveConversation();
        } catch (e) {
          state.messages.push({ role: 'assistant', content: `Error preparando comando: ${e.message || e}` });
          renderMessages();
        }
        return;
      }

      // For slash tools: run LIVE investigation, then send enriched message to PS4.
      setGenerating(true);
      const invMsg = { role: 'assistant', content: '', investigation: { kind: slash.cmd, query: slash.arg, status: 'Starting...', steps: [], sources: [], items: [] } };
      state.messages.push(invMsg);
      renderMessages();
      let toolRes = null;
      try {
        toolRes = await runInvestigationUI(slash.cmd, slash.arg, invMsg);
        invMsg.content = toolRes && toolRes.ok
          ? `Research /${slash.cmd} completed (${(toolRes.sources||[]).length} source(s) verified).`
          : `Research /${slash.cmd} has problems: ${(toolRes && toolRes.error) || 'no results'}`;
        invMsg.toolInfo = toolRes;
        renderMessages();
      } catch (e) {
        invMsg.content = `Error in /${slash.cmd}: ${e.message || e}`;
        renderMessages();
        setGenerating(false);
        setStatus('Ready');
        await persistActiveConversation();
        return;
      }

      if (toolRes && toolRes.ok && toolRes.context) {
        const original = text;
        const enriched = `${original}\n\n[TOOL CONTEXT]\n${toolRes.context}\n\n[INSTRUCTIONS]\nAnswer using ONLY the context above when relevant. Cite sources as [S1], [S2]. If evidence is missing, reply exactly: "Not found in reviewed sources" and explain what was missing. Do not invent links.`;
        const lastUserIdx = findLastIndex(state.messages, m => m.role === 'user');
        const prev = state.messages[lastUserIdx].content;
        state.messages[lastUserIdx].content = enriched;
        await sendToModel(true);
        if (state.messages[lastUserIdx]) state.messages[lastUserIdx].content = prev;
        await persistActiveConversation();
        return;
      } else {
        await sendToModel(true);
        await persistActiveConversation();
        return;
      }
    }
    // Normal message
    await sendToModel(true);
  }

  function findLastIndex(arr, fn) {
    for (let i = arr.length - 1; i >= 0; i--) if (fn(arr[i], i)) return i;
    return -1;
  }

  async function sendToModel(persistAfter = true) {
    // Build messages payload (only role/content)
    const payloadMessages = state.messages
      .filter(m => m.role === 'user' || m.role === 'assistant')
      .map(m => ({ role: m.role, content: m.content || '' }));

    const assistantMsg = { role: 'assistant', content: '', reasoning: '', reasoningStreaming: false };
    state.messages.push(assistantMsg);
    renderMessages();

    setGenerating(true);
    setStatus('Contacting the PS4...');
    state.abortController = new AbortController();

    let gotAny = false;
    try {
      const res = await fetch('/api/chat', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          messages: payloadMessages,
          think: !!state.think,
          auto_tools: true,
          conversation_id: state.activeId,
          search_mode: state.searchMode || 'auto',
        }),
        signal: state.abortController.signal,
      });

      if (!res.ok) {
        const txt = await res.text();
        throw new Error(txt || `HTTP ${res.status}`);
      }

      setStatus('Waiting for the PS4 response...', 'thinking');
      const reader = res.body.getReader();
      const decoder = new TextDecoder();
      let buffer = '';

      while (true) {
        const { value, done } = await reader.read();
        if (done) break;
        buffer += decoder.decode(value, { stream: true });

        // Parse SSE events separated by blank line
        let sep;
        while ((sep = buffer.indexOf('\n\n')) !== -1) {
          const rawEvent = buffer.slice(0, sep);
          buffer = buffer.slice(sep + 2);
          handleSSEEvent(rawEvent, assistantMsg);
          gotAny = true;
        }
      }
      // flush remaining
      if (buffer.trim()) {
        handleSSEEvent(buffer, assistantMsg);
      }
    } catch (e) {
      if (e.name === 'AbortError') {
        if (!assistantMsg.content && !assistantMsg.reasoning) {
          assistantMsg.content = '_Generation stopped._';
        } else {
          assistantMsg.content += '\n\n_[Generation stopped]_';
        }
      } else {
        assistantMsg.content = (assistantMsg.content ? assistantMsg.content + '\n\n' : '') + `Error: ${e.message || e}`;
      }
    } finally {
      assistantMsg.reasoningStreaming = false;
      setGenerating(false);
      state.abortController = null;
      setStatus('Ready');
      updateLastAssistantInDOM();
      if (persistAfter) await persistActiveConversation();
      refreshHealth();
    }
  }

  function handleSSEEvent(rawEvent, assistantMsg) {
    // Parse SSE lines
    const lines = rawEvent.split(/\n/);
    let eventName = 'message';
    const dataLines = [];
    for (const line of lines) {
      if (line.startsWith('event:')) eventName = line.slice(6).trim();
      else if (line.startsWith('data:')) dataLines.push(line.slice(5).trimStart());
      // ignore comments/others
    }
    const dataStr = dataLines.join('\n').trim();
    if (!dataStr || dataStr === 'ping') return;
    let data;
    try { data = JSON.parse(dataStr); } catch { data = { raw: dataStr }; }

    switch (eventName) {
      case 'status': {
        const text = data.message || data.status || '';
        if (text) setStatus(text, data.phase === 'thinking' ? 'thinking' : '');
        break;
      }
      case 'delta': {
        const chunk = data.content || '';
        if (chunk) {
          assistantMsg.content += chunk;
          updateLastAssistantInDOM();
        }
        break;
      }
      case 'reasoning': {
        const chunk = data.content || '';
        if (chunk) {
          assistantMsg.reasoning = (assistantMsg.reasoning || '') + chunk;
          assistantMsg.reasoningStreaming = true;
          updateLastAssistantInDOM();
        }
        break;
      }
      case 'usage': {
        if (data.usage) updateTokenStats(data.usage);
        break;
      }
      case 'tool': {
        // tool status from backend tool-calling loop
        const name = data.name || data.tool || 'tool';
        const status = data.status || '';
        if (status === 'running') {
          setStatus(`Tool: ${name}...`);
          assistantMsg._toolLive = assistantMsg._toolLive || { kind: name, query: data.query || '', status: `Executing ${name}...`, steps: [], sources: [], items: [], done:false };
          assistantMsg._toolLive.status = `Executing ${name}...`;
          if (data.query) assistantMsg._toolLive.query = data.query;
          if (data.url) assistantMsg._toolLive.steps.push({ message: `Opening: ${name}`, url: data.url, phase: 'search' });
          assistantMsg.investigation = assistantMsg._toolLive;
        } else if (status === 'done') {
          setStatus(`Tool ${name} ready`);
          if (assistantMsg._toolLive) { assistantMsg._toolLive.status = `Tool ${name} completed`; assistantMsg._toolLive.done = true; }
        }
        updateLastAssistantInDOM();
        break;
      }
      case 'meta': {
        if (data.note) setStatus(data.note);
        if (data.warning) console.warn(data.warning);
        if (data.sources && Array.isArray(data.sources)) {
          assistantMsg.toolInfo = assistantMsg.toolInfo || {};
          assistantMsg.toolInfo.sources = data.sources;
          if (assistantMsg._toolLive) {
            assistantMsg._toolLive.sources = data.sources;
            assistantMsg._toolLive.items = (data.sources || []).map(s => ({ title: s.title, url: s.url, snippet: s.snippet }));
          }
        }
        updateLastAssistantInDOM();
        break;
      }
      case 'error': {
        const msg = data.message || 'Unknown error';
        assistantMsg.content += (assistantMsg.content ? '\n\n' : '') + `Error: ${msg}`;
        updateLastAssistantInDOM();
        break;
      }
      case 'done': {
        if (data.usage) updateTokenStats(data.usage);
        assistantMsg.reasoningStreaming = false;
        updateLastAssistantInDOM();
        break;
      }
      default:
        // ignore
        break;
    }
  }
  // ---------- Wiring ----------
  function bindEvents() {
    $('sendBtn').addEventListener('click', onSendClick);

    $('prompt').addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey) {
        e.preventDefault();
        onSendClick();
      }
    });
    $('prompt').addEventListener('input', autoGrow);

    $('newChatBtn').addEventListener('click', createNewChat);

    $('saveUrlBtn').addEventListener('click', async () => {
      const ps4_url = $('ps4Url').value.trim();
      try {
        await saveConfig({ ps4_url });
        setStatus('URL saved');
        refreshHealth();
      } catch (e) { setStatus('Error saving URL'); }
    });

    $('ps4Url').addEventListener('change', async () => {
      try { await saveConfig({ ps4_url: $('ps4Url').value.trim() }); refreshHealth(); } catch {}
    });

    $('saveLibraryBtn').addEventListener('click', async () => {
      try {
        await saveConfig({ library_path: $('libraryPath').value.trim() });
        setStatus('Library path saved');
      } catch (e) { setStatus('Error saving path'); }
    });

    $('libraryPath').addEventListener('change', async () => {
      try { await saveConfig({ library_path: $('libraryPath').value.trim() }); } catch {}
    });

    $('profileSelect').addEventListener('change', async () => {
      try {
        await saveConfig({ system_profile: $('profileSelect').value });
        syncProfileEditor();
        setStatus(`Profile: ${$('profileSelect').value}`);
      } catch (e) { setStatus('Error saving profile'); }
    });

    $('saveProfileBtn').addEventListener('click', async () => {
      if (!state.config) return;
      const name = $('profileName').value.trim();
      const prompt = $('profilePrompt').value.trim();
      if (!name || !prompt) { setStatus('Name and prompt required'); return; }
      const profiles = JSON.parse(JSON.stringify(state.config.system_profiles || []));
      const current = state.config.system_profile;
      const idx = profiles.findIndex(p => p.name === current);
      if (idx >= 0) profiles[idx] = { name, prompt };
      else profiles.push({ name, prompt });
      try {
        await saveConfig({ system_profiles: profiles, system_profile: name });
        renderProfiles();
        setStatus('Profile saved');
      } catch (e) { setStatus('Error saving profile'); }
    });

    $('newProfileBtn').addEventListener('click', async () => {
      if (!state.config) return;
      const name = prompt('New profile name:');
      if (!name) return;
      const profiles = JSON.parse(JSON.stringify(state.config.system_profiles || []));
      if (profiles.some(p => p.name === name.trim())) { setStatus('A profile with that name already exists'); return; }
      profiles.push({ name: name.trim(), prompt: 'You are ps4-ai, a local assistant. Answer with precision and do not invent sources.' });
      try {
        await saveConfig({ system_profiles: profiles, system_profile: name.trim() });
        renderProfiles();
        setStatus('Profile created');
      } catch (e) { setStatus('Error creating profile'); }
    });

    $('delProfileBtn').addEventListener('click', async () => {
      if (!state.config) return;
      const profiles = JSON.parse(JSON.stringify(state.config.system_profiles || []));
      if (profiles.length <= 1) { setStatus('At least one profile is required'); return; }
      const current = state.config.system_profile;
      const idx = profiles.findIndex(p => p.name === current);
      if (idx < 0) return;
      if (!confirm(`Eliminar perfil "${current}"?`)) return;
      profiles.splice(idx, 1);
      try {
        await saveConfig({ system_profiles: profiles, system_profile: profiles[0].name });
        renderProfiles();
        setStatus('Profile deleted');
      } catch (e) { setStatus('Error deleting profile'); }
    });

    $('btnThink').addEventListener('click', () => {
      state.think = !state.think;
      $('btnThink').classList.toggle('active', state.think);
      $('btnThink').setAttribute('aria-pressed', state.think ? 'true' : 'false');
      setStatus(state.think ? 'Think enabled' : 'Think disabled');
    });

    // Logs modal
    const logsModal = $('logsModal');
    const openLogs = async () => { logsModal.classList.remove('hidden'); await refreshLogs(); };
    const closeLogs = () => logsModal.classList.add('hidden');
    $('btnLogs').addEventListener('click', openLogs);
    $('closeLogsBtn').addEventListener('click', closeLogs);
    $('logsBackdrop').addEventListener('click', closeLogs);
    $('refreshLogsBtn').addEventListener('click', refreshLogs);
    $('clearLogsBtn').addEventListener('click', async () => { await api('/api/logs', {method:'DELETE'}); await refreshLogs(); });

    $('btnToolWeb').addEventListener('click', () => insertSlash('/web '));
    $('btnToolGh').addEventListener('click', () => insertSlash('/gh '));
    $('btnToolWiki').addEventListener('click', () => insertSlash('/wiki '));
    $('btnToolArxiv').addEventListener('click', () => insertSlash('/arxiv '));
    $('btnToolDocs').addEventListener('click', () => insertSlash('/docs '));
    $('btnToolUrl').addEventListener('click', () => insertSlash('/url '));
    $('btnToolArbol').addEventListener('click', () => insertSlash('/arbol '));
    $('btnToolMulti').addEventListener('click', () => insertSlash('/multi '));
    $('btnToolCmd').addEventListener('click', () => insertSlash('/cmd '));

    // Delegate quick cards when empty state re-renders
    document.addEventListener('click', (e) => {
      const btn = e.target.closest('.quick-card');
      if (!btn) return;
      $('prompt').value = btn.getAttribute('data-prompt') || '';
      autoGrow();
      $('prompt').focus();
    });
  }

  function insertSlash(prefix) {
    const p = $('prompt');
    const v = p.value;
    if (v.startsWith(prefix)) {
      p.focus();
      return;
    }
    // replace existing slash command prefix if present
    const replaced = v.replace(/^\/(web|gh|wiki|arxiv|docs|url|arbol|multi|cmd)\s+/, '');
    p.value = prefix + (replaced === v ? v : replaced);
    autoGrow();
    p.focus();
  }

  async function refreshLogs() {
    try {
      const data = await api('/api/logs');
      const items = data.items || [];
      if (!items.length) { $('logsPre').textContent = '(no logs)'; return; }
      const lines = items.slice(-80).map((it, i) => {
        const ts = it.ts ? new Date(it.ts * 1000).toLocaleTimeString() : '';
        return `#${i+1} [${ts}] ${it.kind || 'log'}\n${JSON.stringify(it, null, 2)}`;
      });
      $('logsPre').textContent = lines.join('\n\n-----------------------------\n\n');
      $('logsPre').scrollTop = $('logsPre').scrollHeight;
    } catch (e) {
      $('logsPre').textContent = 'Error loading logs: ' + (e.message || e);
    }
  }

  async function init() {
    bindEvents();
    autoGrow();
    saveSessionTokensToUI();
    try {
      await loadConfig();
    } catch (e) {
      console.error('config load failed', e);
      setStatus('Error loading configuration');
    }
    try {
      await loadHistory();
      if (state.activeId) {
        try { await openConversation(state.activeId); } catch { renderMessages(); }
      } else if (state.conversations.length) {
        await openConversation(state.conversations[0].id);
      } else {
        renderMessages();
      }
    } catch (e) {
      console.error('history load failed', e);
      renderMessages();
    }

    refreshHealth();
    state.healthTimer = setInterval(refreshHealth, 5000);
  }

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', init);
  else init();

  async function runInvestigationUI(cmd, arg, msgObj) {
    const kindMap = { gh: 'github', wiki: 'wikipedia' };
    const kind = kindMap[cmd] || cmd;
    msgObj.investigation = msgObj.investigation || { kind, query: arg, status: 'Starting...', steps: [], sources: [], items: [] };
    msgObj.investigation.status = 'Starting investigation...';
    renderMessages();

    const res = await fetch('/api/investigate', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ kind, query: arg, library_path: $('libraryPath').value.trim() || null }),
    });
    if (!res.ok) {
      const t = await res.text();
      throw new Error(t || `HTTP ${res.status}`);
    }
    const reader = res.body.getReader();
    const decoder = new TextDecoder();
    let buffer = '';
    let finalResult = null;

    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      buffer += decoder.decode(value, { stream: true });
      let sep;
      while ((sep = buffer.indexOf('\n\n')) !== -1) {
        const rawEvent = buffer.slice(0, sep);
        buffer = buffer.slice(sep + 2);
        const evt = parseSSEEvent(rawEvent);
        if (!evt) continue;
        if (evt.event === 'status') {
          const msg = evt.data.message || 'Working...';
          msgObj.investigation.status = msg;
          msgObj.investigation.steps.push({ message: msg, url: evt.data.url || null, phase: evt.data.phase || '' });
          setStatus(msg);
          renderMessages();
        } else if (evt.event === 'results') {
          msgObj.investigation.items = evt.data.items || [];
          renderMessages();
        } else if (evt.event === 'source') {
          msgObj.investigation.sources.push(evt.data);
          renderMessages();
        } else if (evt.event === 'source_error') {
          msgObj.investigation.steps.push({ message: `Error reading ${evt.data.url || ''}: ${evt.data.error || ''}`, url: evt.data.url || null, phase: 'error' });
          renderMessages();
        } else if (evt.event === 'error') {
          throw new Error(evt.data.message || 'Research error');
        } else if (evt.event === 'done') {
          finalResult = evt.data;
          msgObj.investigation.status = 'Research complete';
          msgObj.investigation.done = true;
          setStatus('Research complete');
          renderMessages();
        }
      }
    }
    return finalResult || { ok: false, error: 'No research result', context: '', sources: [], items: [], tool: kind, query: arg };
  }

  function parseSSEEvent(rawEvent) {
    const lines = rawEvent.split(/\n/);
    let eventName = 'message';
    const dataLines = [];
    for (const line of lines) {
      if (line.startsWith('event:')) eventName = line.slice(6).trim();
      else if (line.startsWith('data:')) dataLines.push(line.slice(5).trimStart());
    }
    const dataStr = dataLines.join('\n').trim();
    if (!dataStr || dataStr === 'ping') return null;
    let data;
    try { data = JSON.parse(dataStr); } catch { data = { raw: dataStr }; }
    return { event: eventName, data };
  }

})();