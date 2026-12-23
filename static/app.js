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
    currentStreamChatId: null,
    sessionTokens: { prompt: 0, completion: 0, total: 0, cached: null },
    tokensByChat: {},
    healthTimer: null,
    searchMode: 'auto',
    lastModel: '-',
    editingProfileName: undefined,
    showReasoning: true,
    showActivity: true,
    slashItems: [],
    slashIndex: 0,
    workspaceAvailable: false,
    workspaceOpen: false,
    workspaceFiles: [],
    selectedWorkspaceFile: null,
    followOutput: true,
    outputPendingScroll: false,
    desktopNotifications: false,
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

  function isChatNearBottom() {
    const chat = $('chat');
    return chat.scrollHeight - chat.scrollTop - chat.clientHeight < 96;
  }

  function updateJumpToLatest() {
    $('jumpToLatest').classList.toggle('hidden', !state.outputPendingScroll);
  }

  function scrollToBottom(force = false) {
    const chat = $('chat');
    if (force) {
      state.followOutput = true;
      state.outputPendingScroll = false;
    }
    if (!state.followOutput) {
      updateJumpToLatest();
      return;
    }
    chat.scrollTop = chat.scrollHeight;
    updateJumpToLatest();
  }

  function followLatestOutput() {
    state.followOutput = true;
    state.outputPendingScroll = false;
    scrollToBottom(true);
  }

  function handleChatScroll() {
    if (isChatNearBottom()) {
      state.followOutput = true;
      state.outputPendingScroll = false;
    } else {
      state.followOutput = false;
      if (state.generating) state.outputPendingScroll = true;
    }
    updateJumpToLatest();
  }

  function setStatus(text, kind='') { const el=$('statusLine'); el.textContent = text; el.className = 'muted small' + (kind ? ' status-' + kind : ''); }

  function updateNotificationButton() {
    const button = $('toggleNotifications');
    if (!button) return;
    const supported = 'Notification' in window;
    button.disabled = !supported;
    button.classList.toggle('active', state.desktopNotifications);
    button.setAttribute('aria-pressed', String(state.desktopNotifications));
    button.textContent = state.desktopNotifications ? 'Notify: On' : 'Notify';
    button.title = supported
      ? state.desktopNotifications ? 'Disable desktop notifications' : 'Enable desktop notifications when replies finish'
      : 'Desktop notifications are not supported in this browser';
  }

  function initializeNotifications() {
    try {
      state.desktopNotifications = localStorage.getItem('ichatty.desktopNotifications') === 'true'
        && 'Notification' in window
        && Notification.permission === 'granted';
    } catch {
      state.desktopNotifications = false;
    }
    updateNotificationButton();
  }

  function showToast(message, kind = 'info') {
    const toast = document.createElement('div');
    toast.className = `app-toast ${kind}`;
    toast.setAttribute('role', kind === 'error' ? 'alert' : 'status');
    toast.textContent = message;
    $('toastRegion').appendChild(toast);
    setTimeout(() => {
      toast.classList.add('leaving');
      setTimeout(() => toast.remove(), 220);
    }, 5000);
  }

  async function toggleDesktopNotifications() {
    if (state.desktopNotifications) {
      state.desktopNotifications = false;
      try { localStorage.setItem('ichatty.desktopNotifications', 'false'); } catch {}
      updateNotificationButton();
      showToast('Desktop notifications are off.');
      return;
    }
    if (!('Notification' in window)) {
      showToast('This browser does not support desktop notifications.', 'error');
      return;
    }
    try {
      const permission = Notification.permission === 'default'
        ? await Notification.requestPermission()
        : Notification.permission;
      state.desktopNotifications = permission === 'granted';
      try { localStorage.setItem('ichatty.desktopNotifications', String(state.desktopNotifications)); } catch {}
      updateNotificationButton();
      showToast(state.desktopNotifications
        ? 'Desktop notifications are on.'
        : 'Notification permission was not granted. You can enable it in browser settings.',
      state.desktopNotifications ? 'success' : 'error');
    } catch (error) {
      showToast(`Could not enable notifications: ${error.message || error}`, 'error');
    }
  }

  function notifyResponseFinished(conversationId) {
    const conversation = state.conversations.find(item => item.id === conversationId);
    const title = conversation && conversation.title ? conversation.title : 'Chat';
    showToast(`La respuesta terminó${title !== 'Chat' ? ` · ${title}` : ''}.`, 'success');
    if (!state.desktopNotifications || document.visibilityState !== 'hidden') return;
    try {
      const notification = new Notification(`IChatty · ${title}`, {
        body: 'La respuesta terminó.',
        tag: `ichatty-${conversationId || 'chat'}`,
      });
      notification.onclick = () => {
        window.focus();
        notification.close();
      };
    } catch (error) {
      showToast(`Could not show desktop notification: ${error.message || error}`, 'error');
    }
  }

  const SLASH_COMMANDS = [
    { command: '/web', label: 'Search the web', description: 'Current and general information' },
    { command: '/gh', label: 'Search GitHub', description: 'Repositories and implementation examples' },
    { command: '/wiki', label: 'Search Wikipedia', description: 'Background and overview' },
    { command: '/arxiv', label: 'Search arXiv', description: 'Scientific papers and research' },
    { command: '/docs', label: 'Search documentation', description: 'Frameworks, APIs, and languages' },
    { command: '/url', label: 'Read a page', description: 'Extract evidence from a URL' },
    { command: '/arbol', label: 'Search local library', description: 'Find local .md and .txt notes' },
    { command: '/multi', label: 'Multi-source research', description: 'Compare evidence across sources' },
    { command: '/create', label: 'Create project workspace', description: 'Prepare a private folder for this chat' },
    { command: '/cmd', label: 'Plan a command', description: 'Command execution always asks for confirmation' },
  ];

  function updateVisibilityButtons() {
    for (const [id, active] of [['toggleThinking', state.showReasoning], ['toggleActivity', state.showActivity]]) {
      const button = $(id);
      if (!button) continue;
      button.classList.toggle('active', active);
      button.setAttribute('aria-pressed', String(active));
    }
  }

  function updateSlashMenu() {
    const menu = $('slashMenu');
    const input = $('prompt');
    const value = input.value;
    const match = value.match(/^(\/[^\s]*)$/);
    if (!match) {
      state.slashItems = [];
      menu.classList.add('hidden');
      input.setAttribute('aria-expanded', 'false');
      return;
    }
    const prefix = match[1].toLowerCase();
    const items = SLASH_COMMANDS.filter(item => item.command.startsWith(prefix));
    if (!items.length) {
      state.slashItems = [];
      menu.classList.add('hidden');
      input.setAttribute('aria-expanded', 'false');
      return;
    }
    state.slashItems = items;
    state.slashIndex = Math.min(state.slashIndex, items.length - 1);
    menu.innerHTML = items.map((item, index) => `
      <button type="button" class="slash-option${index === state.slashIndex ? ' selected' : ''}" role="option" aria-selected="${index === state.slashIndex}" data-slash-index="${index}">
        <span class="slash-command">${esc(item.command)}</span>
        <span class="slash-option-copy"><strong>${esc(item.label)}</strong><small>${esc(item.description)}</small></span>
      </button>`).join('');
    menu.classList.remove('hidden');
    input.setAttribute('aria-expanded', 'true');
    menu.querySelectorAll('[data-slash-index]').forEach(button => {
      button.addEventListener('mousedown', event => event.preventDefault());
      button.addEventListener('click', () => selectSlashCommand(Number(button.dataset.slashIndex)));
    });
  }

  function selectSlashCommand(index) {
    const item = state.slashItems[index];
    if (!item) return;
    const input = $('prompt');
    const value = input.value;
    input.value = `${item.command} `;
    input.focus();
    autoGrow();
    state.slashItems = [];
    $('slashMenu').classList.add('hidden');
    input.setAttribute('aria-expanded', 'false');
  }

  function toggleUiPreference(key) {
    state[key] = !state[key];
    try { localStorage.setItem(`ichatty.${key}`, String(state[key])); } catch {}
    updateVisibilityButtons();
    renderMessages();
  }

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

  function classifyTask(text) {
    const value = String(text || '');
    if (/^\/create\b/i.test(value)) return { kind: 'workspace', status: 'Preparando el workspace de este chat…' };
    if (/\b(code|coding|program|programa|programar|programación|implement|debug|function|class|código|implementar|depurar|función|archivo|crear|construir|aplicación|app|script|software)\b/i.test(value)) {
      return { kind: 'coding', status: 'Planificando los cambios de código…' };
    }
    if (/\b(search|research|investigate|sources|buscar|busca|investigar|investiga|investigación|fuentes|consulta|información|búsqueda)\b/i.test(value)) {
      return { kind: 'research', status: 'Preparando la investigación…' };
    }
    return { kind: 'general', status: 'Analizando tu solicitud…' };
  }

  function localizeActivity(message, taskKind = 'general') {
    const value = String(message || '').trim();
    const rules = [
      [/^Thinking\s*\/\s*queued for the local AI/i, () => 'Esperando turno para usar la IA local…'],
      [/^Generating response/i, () => 'Preparando la respuesta…'],
      [/^Thinking\.{3}$/i, () => taskKind === 'coding' ? 'Planificando la solución de código…' : 'Analizando tu solicitud…'],
      [/^Analyzing tool results/i, () => 'Revisando los resultados de las herramientas…'],
      [/^Searching DuckDuckGo:\s*(.*)$/i, (_, query) => `Buscando en la web: ${query}`],
      [/^Searching GitHub:\s*(.*)$/i, (_, query) => `Buscando proyectos en GitHub: ${query}`],
      [/^Searching Wikipedia:\s*(.*)$/i, (_, query) => `Consultando Wikipedia: ${query}`],
      [/^Searching arXiv:\s*(.*)$/i, (_, query) => `Buscando artículos en arXiv: ${query}`],
      [/^Searching documentation:\s*(.*)$/i, (_, query) => `Buscando documentación: ${query}`],
      [/^Searching local library:\s*(.*)$/i, (_, query) => `Buscando en la biblioteca local: ${query}`],
      [/^Searching (\d+) sources in parallel:\s*(.*)$/i, (_, count, query) => `Investigando en ${count} fuentes: ${query}`],
      [/^No results, retrying with:\s*(.*)$/i, (_, query) => `Refinando la búsqueda: ${query}`],
      [/^Reading source\s+(S\d+):\s*(.*)$/i, (_, id, title) => `Leyendo fuente ${id}: ${title}`],
      [/^Reading README:\s*(.*)$/i, (_, repo) => `Leyendo el README de ${repo}…`],
      [/^Reading page:\s*(.*)$/i, (_, url) => `Leyendo la página: ${url}`],
    ];
    for (const [pattern, format] of rules) {
      const match = value.match(pattern);
      if (match) return format(...match);
    }
    return value;
  }

  function toolActivity(name, status, query = '') {
    const key = String(name || '').toLowerCase();
    const labels = {
      web_search: 'Buscando en la web',
      github_search: 'Buscando en GitHub',
      wikipedia_search: 'Consultando Wikipedia',
      arxiv_search: 'Buscando artículos en arXiv',
      docs_search: 'Buscando documentación',
      read_url: 'Leyendo una página',
      search_arbol: 'Buscando en la biblioteca local',
      multi_search: 'Investigando en varias fuentes',
      workspace_list: 'Revisando los archivos del proyecto',
      workspace_read: 'Leyendo un archivo del proyecto',
      workspace_write: 'Creando o editando archivos del proyecto',
      propose_cmd: 'Preparando un comando para confirmar',
    };
    const label = labels[key] || `Ejecutando ${toolLabel(key)}`;
    if (status === 'done') {
      const completed = {
        web_search: 'Resultados web listos; analizándolos…',
        github_search: 'Resultados de GitHub listos; comparándolos…',
        wikipedia_search: 'Información de Wikipedia lista; revisándola…',
        arxiv_search: 'Artículos reunidos; revisando los resultados…',
        docs_search: 'Documentación reunida; revisando los resultados…',
        read_url: 'Página leída; analizando su contenido…',
        search_arbol: 'Resultados locales listos; revisándolos…',
        multi_search: 'Fuentes reunidas; comparando resultados…',
        workspace_list: 'Archivos del proyecto revisados.',
        workspace_read: 'Archivo leído; preparando cambios…',
        workspace_write: 'Archivos del proyecto actualizados.',
        propose_cmd: 'Comando listo para que lo revises.',
      };
      return completed[key] || 'Herramienta terminada; revisando resultados…';
    }
    const detail = String(query || '').trim().slice(0, 120);
    return detail ? `${label}: ${detail}` : `${label}…`;
  }

  // ---------- Assistants / avatars ----------
  function activeProfile() {
    const profiles = (state.config && state.config.system_profiles) || [];
    const name = state.config && state.config.system_profile;
    return profiles.find(p => p.name === name) || profiles[0] || null;
  }

  function avatarURL(value) {
    const v = String(value || '').trim();
    if (v.startsWith('data:image/') || /^https?:\/\//i.test(v)) return v;
    return '';
  }

  function validateAvatar(value) {
    const v = String(value || '').trim();
    if (!v) return '';
    if (v.startsWith('data:image/')) return v.length <= 200000 ? v : null;
    if (/^https?:\/\//i.test(v)) return v.length <= 2048 ? v : null;
    return [...v].length <= 16 ? v : null;
  }

  function avatarContent(avatar, label) {
    const url = avatarURL(avatar);
    if (url) return `<img src="${esc(url)}" alt="${esc(label || 'Assistant')}" />`;
    const glyph = String(avatar || '').trim();
    return esc(glyph || '◆');
  }

  function renderProfileList() {
    const list = $('profileList');
    if (!list || !state.config) return;
    list.innerHTML = '';
    const profiles = state.config.system_profiles || [];
    const active = state.config.system_profile;
    const editing = state.editingProfileName === '' ? '' : (state.editingProfileName || active);
    for (const p of profiles) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'profile-item' + (p.name === editing ? ' selected' : '') + (p.name === active ? ' active' : '');
      btn.innerHTML = `<span class="avatar avatar-sm">${avatarContent(p.avatar, p.name)}</span>` +
        `<span class="profile-item-name">${esc(p.name)}</span>` +
        (p.name === active ? '<span class="profile-badge">Active</span>' : '');
      btn.onclick = () => {
        state.editingProfileName = p.name;
        syncProfileEditor();
        renderProfileList();
        if (state.config.system_profile !== p.name) {
          saveConfig({ system_profile: p.name }).then(syncProfileUI).catch(() => {});
        }
      };
      list.appendChild(btn);
    }
  }

  function syncProfileEditor() {
    if (!state.config) return;
    const profiles = state.config.system_profiles || [];
    const editing = state.editingProfileName;
    const p = editing
      ? (profiles.find(x => x.name === editing) || profiles.find(x => x.name === state.config.system_profile) || profiles[0])
      : (profiles.find(x => x.name === state.config.system_profile) || profiles[0]);
    if (editing === undefined && p) state.editingProfileName = p.name;
    const nameEl = $('profileName');
    const promptEl = $('profilePrompt');
    const avatarEl = $('profileAvatar');
    if (nameEl) nameEl.value = p ? (p.name || '') : '';
    if (promptEl) promptEl.value = p ? (p.prompt || '') : '';
    if (avatarEl) avatarEl.value = p ? (p.avatar || '') : '';
    updateAvatarPreview();
  }

  function updateAvatarPreview() {
    const preview = $('profileAvatarPreview');
    if (!preview) return;
    preview.innerHTML = avatarContent($('profileAvatar') ? $('profileAvatar').value : '', $('profileName') ? $('profileName').value : '');
  }

  function syncProfileUI() {
    const p = activeProfile();
    const name = p ? (p.name || 'Assistant') : 'Assistant';
    const avatar = p ? p.avatar : '';
    const brand = $('brandAvatar');
    if (brand) brand.innerHTML = avatarContent(avatar, name);
    const pillAvatar = $('activeProfileAvatar');
    if (pillAvatar) pillAvatar.innerHTML = avatarContent(avatar, name);
    const pillName = $('activeProfileName');
    if (pillName) pillName.textContent = name;
    const btn = $('activeProfileBtn');
    if (btn) btn.title = `Edit ${name}`;
    const emptyIcon = $('emptyIcon');
    if (emptyIcon) emptyIcon.innerHTML = avatarContent(avatar, name);
    const emptyTitle = $('emptyTitle');
    if (emptyTitle) emptyTitle.textContent = name;
    renderProfileList();
    if (state.messages && state.messages.length) renderMessages();
  }


  function autoGrow() {
    const el = $('prompt');
    el.style.height = 'auto';
    el.style.height = Math.min(el.scrollHeight, 220) + 'px';
  }

  function activeConversation() {
    return state.conversations.find(c => c.id === state.activeId) || null;
  }

  function emptyTokenStats() {
    return { prompt: 0, completion: 0, total: 0, cached: null };
  }

  function updateChatBar() {
    const title = $('chatTitle');
    const meta = $('chatMeta');
    if (title) {
      const conv = state.conversations.find(c => c.id === state.activeId);
      title.textContent = (conv && conv.title) || 'New chat';
      title.title = title.textContent;
    }
    if (meta) {
      const count = state.messages.filter(m => m.role === 'user' || m.role === 'assistant').length;
      const total = state.sessionTokens.total || 0;
      meta.textContent = `${count} message${count === 1 ? '' : 's'} · ${total.toLocaleString('en-US')} tokens`;
    }
  }

  function resetSessionTokensForChat(chatId) {
    const key = chatId || '__none__';
    if (!state.tokensByChat[key]) state.tokensByChat[key] = emptyTokenStats();
    state.sessionTokens = { ...state.tokensByChat[key] };
    saveSessionTokensToUI();
  }

  function saveSessionTokensToUI() {
    $('statPrompt').textContent = String(state.sessionTokens.prompt || 0);
    $('statCompletion').textContent = String(state.sessionTokens.completion || 0);
    $('statTotal').textContent = String(state.sessionTokens.total || 0);
    $('statCached').textContent = state.sessionTokens.cached == null ? '-' : String(state.sessionTokens.cached);
    updateChatBar();
  }

  function updateTokenStats(usage, chatId) {
    if (!usage) return;
    const targetId = chatId || state.activeId || '__none__';
    if (!state.tokensByChat[targetId]) state.tokensByChat[targetId] = emptyTokenStats();
    const bucket = state.tokensByChat[targetId];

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
    bucket.prompt += prompt;
    bucket.completion += completion;
    bucket.total += total;
    if (cached != null) bucket.cached = (bucket.cached || 0) + cached;

    // Only reflect in the visible counters when the usage belongs to the active chat.
    if ((chatId || state.activeId) === state.activeId) {
      state.sessionTokens = { ...bucket };
      saveSessionTokensToUI();
    }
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
        `<button class="copy-btn" onclick="window.copyCode(this)">Copy code</button></div>` +
        `<pre><code>${code}</code></pre></div>`;
    });

    return s;
  }

  window.copyCode = async (btn) => {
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
    $('apiUrl').value = state.config.api_url || '';
    $('libraryPath').value = state.config.library_path || '';
    state.searchMode = state.config.search_mode || 'auto';
    const sm = $('searchMode'); if (sm) sm.value = state.searchMode;
    if (state.config.reasoning_mode) {
      const rm = $('reasoningMode'); if (rm) rm.value = state.config.reasoning_mode;
    }
    syncProfileEditor();
    syncProfileUI();
    resetSessionTokensForChat(state.activeId);
  }

  async function saveConfig(patch) {
    const data = await api('/api/config', { method: 'POST', body: JSON.stringify(patch) });
    state.config = data.config;
    syncProfileEditor();
    syncProfileUI();
    return data;
  }

  function updateWorkspaceButton() {
    const button = $('toggleWorkspace');
    if (!button) return;
    button.classList.toggle('hidden', !state.workspaceAvailable);
    button.setAttribute('aria-expanded', String(state.workspaceOpen));
  }

  function setWorkspacePanel(open, refresh = true) {
    if (open && !state.workspaceAvailable) return;
    state.workspaceOpen = open;
    $('app').classList.toggle('workspace-open', open);
    updateWorkspaceButton();
    if (open && refresh) refreshWorkspace();
  }

  function renderWorkspaceFiles() {
    const tree = $('workspaceTree');
    tree.replaceChildren();
    if (!state.workspaceAvailable) {
      const empty = document.createElement('div');
      empty.className = 'workspace-empty';
      empty.textContent = 'Create a workspace with /create to see its files.';
      tree.appendChild(empty);
      return;
    }
    if (!state.workspaceFiles.length) {
      const empty = document.createElement('div');
      empty.className = 'workspace-empty';
      empty.textContent = 'No files yet. Ask the assistant to create something in this workspace.';
      tree.appendChild(empty);
      return;
    }

    for (const path of state.workspaceFiles) {
      const directory = path.endsWith('/');
      const row = document.createElement(directory ? 'div' : 'button');
      if (!directory) row.type = 'button';
      row.className = 'workspace-file-row' + (directory ? ' directory' : '') +
        (path === state.selectedWorkspaceFile ? ' selected' : '');
      const segments = path.split('/').filter(Boolean);
      const depth = Math.max(0, segments.length - 1);
      row.style.setProperty('--depth', String(depth));
      row.title = path;
      if (!directory) row.setAttribute('role', 'listitem');

      const icon = document.createElement('span');
      icon.className = 'workspace-file-icon';
      icon.textContent = directory ? '▸' : '·';
      const name = document.createElement('span');
      name.className = 'workspace-file-name';
      name.textContent = segments[segments.length - 1] || path;
      row.append(icon, name);
      if (!directory) row.addEventListener('click', () => loadWorkspaceFile(path));
      tree.appendChild(row);
    }
  }

  function showWorkspacePreviewMessage(message) {
    const preview = $('workspacePreview');
    preview.replaceChildren();
    const empty = document.createElement('div');
    empty.className = 'workspace-empty';
    empty.textContent = message;
    preview.appendChild(empty);
  }

  async function loadWorkspaceFile(path) {
    const conversationId = state.activeId;
    if (!conversationId) return;
    state.selectedWorkspaceFile = path;
    renderWorkspaceFiles();
    const preview = $('workspacePreview');
    preview.replaceChildren();
    const heading = document.createElement('div');
    heading.className = 'workspace-preview-head';
    heading.textContent = `${path} · Read-only preview`;
    const loading = document.createElement('div');
    loading.className = 'workspace-empty';
    loading.textContent = 'Loading file…';
    preview.append(heading, loading);
    try {
      const data = await api('/api/workspace/read', {
        method: 'POST',
        body: JSON.stringify({ conversation_id: conversationId, path }),
      });
      if (state.activeId !== conversationId || state.selectedWorkspaceFile !== path) return;
      const content = String(data.content || '');
      const pre = document.createElement('pre');
      pre.textContent = content.length > 120000
        ? `${content.slice(0, 120000)}\n\n[Preview truncated]`
        : content;
      preview.replaceChildren(heading, pre);
    } catch (error) {
      if (state.activeId !== conversationId || state.selectedWorkspaceFile !== path) return;
      const message = document.createElement('div');
      message.className = 'workspace-empty';
      message.textContent = `Could not preview file: ${error.message || error}`;
      preview.replaceChildren(heading, message);
    }
  }

  async function refreshWorkspace() {
    const conversationId = state.activeId;
    if (!conversationId) return;
    try {
      const data = await api('/api/workspace/list', {
        method: 'POST',
        body: JSON.stringify({ conversation_id: conversationId }),
      });
      if (state.activeId !== conversationId) return;
      state.workspaceAvailable = true;
      state.workspaceFiles = data.files || [];
      $('workspaceFileCount').textContent = `${state.workspaceFiles.length} entries`;
      updateWorkspaceButton();
      renderWorkspaceFiles();
      if (state.selectedWorkspaceFile && state.workspaceFiles.includes(state.selectedWorkspaceFile)) {
        await loadWorkspaceFile(state.selectedWorkspaceFile);
      } else {
        state.selectedWorkspaceFile = null;
        showWorkspacePreviewMessage('Select a file to preview it here.');
      }
    } catch (error) {
      if (state.activeId !== conversationId) return;
      if (error.message === 'Workspace not found') {
        state.workspaceAvailable = false;
        state.workspaceFiles = [];
        state.selectedWorkspaceFile = null;
        $('workspaceFileCount').textContent = 'No workspace';
        setWorkspacePanel(false, false);
        updateWorkspaceButton();
        renderWorkspaceFiles();
        showWorkspacePreviewMessage('Create a workspace with /create to preview files here.');
        return;
      }
      showWorkspacePreviewMessage(`Could not load workspace files: ${error.message || error}`);
    }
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
      $('healthBadge').title = h.error ? `${label}: ${h.error}` : `Local AI ${label}`;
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
      item.dataset.id = c.id;
      item.title = c.title || 'Chat';

      const title = document.createElement('div');
      title.className = 'history-title';
      title.textContent = c.title || 'New chat';
      title.onclick = () => openConversation(c.id);

      const rename = document.createElement('button');
      rename.className = 'history-rename';
      rename.type = 'button';
      rename.textContent = '✎';
      rename.title = 'Rename chat';
      rename.setAttribute('aria-label', `Rename ${c.title || 'chat'}`);
      rename.onclick = (ev) => {
        ev.stopPropagation();
        beginRenameConversation(c);
      };

      const del = document.createElement('button');
      del.className = 'history-del';
      del.textContent = '✕';
      del.title = 'Delete';
      del.onclick = async (ev) => {
        ev.stopPropagation();
        await api(`/api/history/${encodeURIComponent(c.id)}`, { method: 'DELETE' });
        delete state.tokensByChat[c.id];
        if (state.activeId === c.id) {
          state.activeId = null;
          state.messages = [];
          resetSessionTokensForChat(null);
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
      item.appendChild(rename);
      item.appendChild(del);
      list.appendChild(item);
    }
    updateChatBar();
  }

  function beginRenameConversation(conversation) {
    const item = [...$('historyList').querySelectorAll('.history-item')]
      .find(row => row.dataset.id === conversation.id);
    if (!item) return;

    const input = document.createElement('input');
    input.className = 'history-title-input';
    input.type = 'text';
    input.maxLength = 80;
    input.value = conversation.title || '';
    input.setAttribute('aria-label', 'Chat title');

    const save = document.createElement('button');
    save.className = 'history-edit-action save';
    save.type = 'button';
    save.textContent = '✓';
    save.title = 'Save title';
    save.setAttribute('aria-label', 'Save chat title');

    const cancel = document.createElement('button');
    cancel.className = 'history-edit-action';
    cancel.type = 'button';
    cancel.textContent = '×';
    cancel.title = 'Cancel';
    cancel.setAttribute('aria-label', 'Cancel renaming');

    const cancelEdit = () => renderHistory();
    const saveEdit = async () => {
      if (save.disabled) return;
      const title = input.value.trim();
      if (!title) {
        input.setCustomValidity('Enter a chat title.');
        input.reportValidity();
        return;
      }
      save.disabled = true;
      cancel.disabled = true;
      try {
        const result = await api(`/api/history/${encodeURIComponent(conversation.id)}/title`, {
          method: 'POST',
          body: JSON.stringify({ title }),
        });
        const local = state.conversations.find(entry => entry.id === conversation.id);
        if (local) {
          local.title = result.title;
          local.title_custom = true;
        }
        if (state.activeId === conversation.id) updateChatBar();
        renderHistory();
        setStatus('Chat renamed.');
      } catch (error) {
        save.disabled = false;
        cancel.disabled = false;
        setStatus(`Could not rename chat: ${error.message || error}`);
        input.focus();
      }
    };

    input.addEventListener('input', () => input.setCustomValidity(''));
    input.addEventListener('keydown', (event) => {
      if (event.key === 'Enter') {
        event.preventDefault();
        saveEdit();
      } else if (event.key === 'Escape') {
        cancelEdit();
      }
    });
    save.addEventListener('click', saveEdit);
    cancel.addEventListener('click', cancelEdit);
    item.replaceChildren(input, save, cancel);
    input.focus();
    input.select();
  }

  async function openConversation(id) {
    if (state.generating) {
      setStatus('Stop the current response before switching chats.');
      return;
    }
    // Never carry token counters across chats.
    resetSessionTokensForChat(id);
    state.followOutput = true;
    state.outputPendingScroll = false;
    state.selectedWorkspaceFile = null;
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
      cmdPlan: m.cmdPlan || null,
    }));
    renderHistory();
    renderMessages();
    scrollToBottom(true);
    showWorkspacePreviewMessage('Select a file to preview it here.');
    await refreshWorkspace();
    setStatus('Ready');
  }

  async function persistActiveConversation() {
    if (!state.activeId) return;
    const existing = activeConversation();
    const titleCustom = !!(existing && existing.title_custom);
    const title = titleCustom ? existing.title : deriveTitle(state.messages);
    const conv = {
      id: state.activeId,
      title,
      title_custom: titleCustom,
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
      const summary = { id: conv.id, title: conv.title, title_custom: conv.title_custom, created_at: conv.created_at, updated_at: conv.updated_at, message_count: conv.messages.length };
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
    if (state.generating) {
      setStatus('Stop the current response before switching chats.');
      return;
    }
    const data = await api('/api/new_chat', { method: 'POST' });
    const conv = data.conversation;
    state.activeId = conv.id;
    state.messages = [];
    state.followOutput = true;
    state.outputPendingScroll = false;
    resetSessionTokensForChat(state.activeId);
    await loadHistory();
    state.activeId = conv.id;
    renderHistory();
    renderMessages();
    state.selectedWorkspaceFile = null;
    await refreshWorkspace();
    $('prompt').focus();
  }
  // ---------- Rendering ----------
  function renderMessages() {
    const wrap = $('messages');
    const chat = $('chat');
    const previousScrollTop = chat.scrollTop;
    wrap.innerHTML = '';

    if (!state.messages.length) {
      const p = activeProfile();
      const name = p ? (p.name || 'Assistant') : 'Assistant';
      wrap.innerHTML = `
        <div class="empty-state" id="emptyState">
          <div class="empty-icon" id="emptyIcon">${avatarContent(p && p.avatar, name)}</div>
          <h1 id="emptyTitle">${esc(name)}</h1>
          <p>A local assistant connected to your local AI server. Each chat keeps its own context and token counts.</p>
        </div>`;
      updateChatBar();
      return;
    }

    for (let i = 0; i < state.messages.length; i++) {
      const m = state.messages[i];
      wrap.appendChild(renderMessage(m, i));
    }
    updateChatBar();
    if (state.followOutput) scrollToBottom();
    else {
      chat.scrollTop = previousScrollTop;
      updateJumpToLatest();
    }
  }

  function createActivityIndicator(text) {
    const activity = document.createElement('div');
    activity.className = 'assistant-activity';
    const pulse = document.createElement('span');
    pulse.className = 'assistant-activity-pulse';
    const label = document.createElement('span');
    label.className = 'assistant-activity-text';
    label.textContent = text;
    activity.append(pulse, label);
    return activity;
  }

  function renderMessage(m, idx) {
    const el = document.createElement('div');
    el.className = `msg ${m.role === 'user' ? 'user' : m.role === 'system' ? 'system assistant' : 'assistant'}`;
    el.dataset.idx = String(idx);

    const meta = document.createElement('div');
    meta.className = 'msg-meta';
    if (m.role === 'user') {
      meta.textContent = 'You';
    } else {
      const p = activeProfile();
      const name = m.role === 'system' ? 'System' : ((p && p.name) || 'Assistant');
      const avatar = m.role === 'system' ? '' : (p && p.avatar);
      const av = document.createElement('span');
      av.className = 'avatar avatar-sm';
      av.innerHTML = avatarContent(avatar, name);
      meta.appendChild(av);
      const label = document.createElement('span');
      label.textContent = name;
      meta.appendChild(label);
    }
    el.appendChild(meta);

    if (m.role === 'assistant' && m.streaming && m.activityStatus) {
      el.appendChild(createActivityIndicator(m.activityStatus));
    }

    if (m.role === 'assistant' && m.reasoning && state.showReasoning) {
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
    bubble.className = 'bubble' + (m.streaming ? ' is-streaming' : '');
    if (m.role === 'user') {
      bubble.textContent = m.content || '';
    } else {
      bubble.innerHTML = renderMarkdown(m.content || '');
    }
    el.appendChild(bubble);

    if (m.cmdPlan) {
      el.appendChild(renderCmdPlanCard(m.cmdPlan, idx));
    }

    if (m.investigation && state.showActivity) {
      el.appendChild(renderInvestigationCard(m.investigation));
    }

    if (state.showActivity && m.toolInfo) el.appendChild(renderToolInfoCard(m.toolInfo));

    return el;
  }

  function renderCmdPlanCard(plan, idx) {
    const card = document.createElement('div');
    card.className = 'tool-card cmd-plan-card';
    const stateLabel = plan.cancelled ? 'Command cancelled' : plan.executed ? 'Command execution started' : 'Proposed command';
    card.innerHTML = `
      <div class="tool-title">${stateLabel}</div>
      <div class="tool-meta">${esc(plan.note || 'Review the command before executing.')}</div>
      <pre><code>${esc(plan.command || '')}</code></pre>
      ${plan.cancelled || plan.executed ? '' : `<div class="tool-actions">
        <button class="btn btn-small" data-action="exec-cmd" data-idx="${idx}">Execute</button>
        <button class="btn btn-small btn-danger" data-action="cancel-cmd" data-idx="${idx}">Cancel</button>
      </div>`}
    `;
    const executeButton = card.querySelector('[data-action="exec-cmd"]');
    const cancelButton = card.querySelector('[data-action="cancel-cmd"]');
    if (executeButton) executeButton.onclick = () => executePlannedCommand(idx);
    if (cancelButton) cancelButton.onclick = () => cancelPlannedCommand(idx);
    return card;
  }

  function renderToolInfoCard(toolInfo) {
    const card = document.createElement('div');
    card.className = 'tool-card tool-info-card';
    const sources = toolInfo.sources || [];
    if (sources.length) {
      card.innerHTML = `<div class="tool-title">Verified sources (${sources.length})</div>` +
        sources.map(source => {
          const safeUrl = esc(source.url || '');
          const link = source.url && source.url.startsWith('http')
            ? `<a href="${safeUrl}" target="_blank" rel="noopener noreferrer">${safeUrl}</a>`
            : `<span class="muted">${safeUrl}</span>`;
          return `<div class="source-item"><div class="source-id">[${esc(source.id || 'S')}]</div><div class="source-body"><div class="source-title">${esc(source.title || 'Source')}</div><div class="source-url">${link}</div><div class="source-snippet">${esc((source.snippet || '').slice(0, 180))}</div></div></div>`;
        }).join('');
    } else {
      card.innerHTML = `<div class="tool-title">Tool: ${esc(toolInfo.tool || 'tool')}</div>` +
        `<div class="tool-meta">${esc(toolInfo.query || '')}</div>` +
        (toolInfo.error ? `<div class="tool-meta" style="color:#f28b82">${esc(toolInfo.error)}</div>` : '') +
        (toolInfo.items && toolInfo.items.length ? `<div class="tool-meta">${toolInfo.items.length} result(s)</div>` : '');
    }
    return card;
  }

  function renderInvestigationCard(inv) {
    const card = document.createElement('details');
    card.className = 'tool-card investigation-card';
    card.open = inv.open === undefined ? !inv.done : !!inv.open;
    card.addEventListener('toggle', () => { inv.open = card.open; });
    const kindLabels = {
      github: 'GitHub', web: 'Web', url: 'URL', arbol: 'Local library',
      wikipedia: 'Wikipedia', arxiv: 'arXiv', docs: 'Docs', multi: 'Multi-source',
      workspace: 'Workspace', workspace_list: 'Workspace files',
      workspace_read: 'Workspace read', workspace_write: 'Workspace write',
    };
    const kindLabel = kindLabels[inv.kind] || inv.kind || 'Tool';
    const steps = (inv.steps || []).slice(-8);
    const sources = inv.sources || [];
    const items = inv.items || [];
    const statusIcon = inv.done ? '✓' : '●';
    const statusClass = inv.done ? 'ok' : 'live';
    card.innerHTML = `
      <summary class="tool-title">Research ${esc(kindLabel)} · ${esc(inv.done ? 'complete' : (inv.status || 'in progress'))}</summary>
      <div class="investigation-body">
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
      ${inv.result ? `<div class="tool-result">${esc(inv.result)}</div>` : ''}
      </div>
    `;
    return card;
  }

  function updateLastAssistantInDOM() {
    // If the user switched chats while a stream is running, don't touch the visible DOM.
    if (state.currentStreamChatId && state.currentStreamChatId !== state.activeId) return;
    // Re-render only last assistant for streaming performance
    const idx = state.messages.length - 1;
    const m = state.messages[idx];
    if (!m || m.role !== 'assistant') { renderMessages(); return; }
    const wrap = $('messages');
    let el = wrap.querySelector(`.msg[data-idx="${idx}"]`);
    if (!el) { renderMessages(); return; }
    let activity = el.querySelector('.assistant-activity');
    if (m.streaming && m.activityStatus) {
      if (!activity) {
        activity = createActivityIndicator(m.activityStatus);
        el.querySelector('.msg-meta').insertAdjacentElement('afterend', activity);
      } else {
        activity.querySelector('.assistant-activity-text').textContent = m.activityStatus;
      }
    } else if (activity) {
      activity.remove();
    }
    // Update reasoning
    let details = el.querySelector('.reasoning');
    if (m.reasoning && state.showReasoning) {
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
      if (m.reasoningStreaming && !m.reasoningAutoOpened) {
        details.open = true;
        m.reasoningAutoOpened = true;
      }
    } else if (details) {
      details.remove();
    }
    const bubble = el.querySelector('.bubble');
    bubble.classList.toggle('is-streaming', !!m.streaming);
    bubble.innerHTML = renderMarkdown(m.content || (m.reasoningStreaming ? '' : ''));
    let oldCmd = el.querySelector('.cmd-plan-card');
    if (m.cmdPlan) {
      const newCmd = renderCmdPlanCard(m.cmdPlan, idx);
      if (oldCmd) oldCmd.replaceWith(newCmd);
      else el.appendChild(newCmd);
    } else if (oldCmd) {
      oldCmd.remove();
    }
    const oldToolInfo = el.querySelector('.tool-info-card');
    if (m.toolInfo && state.showActivity) {
      const newToolInfo = renderToolInfoCard(m.toolInfo);
      if (oldToolInfo) oldToolInfo.replaceWith(newToolInfo);
      else el.appendChild(newToolInfo);
    } else if (oldToolInfo) {
      oldToolInfo.remove();
    }
    // refresh investigation card if present
    const oldInv = el.querySelector('.investigation-card');
    if (m.investigation && state.showActivity) {
      const newInv = renderInvestigationCard(m.investigation);
      if (oldInv) oldInv.replaceWith(newInv);
      else el.appendChild(newInv);
    } else if (oldInv) {
      oldInv.remove();
    }
    scrollToBottom();
  }

  // ---------- Slash command local execution ----------
  function parseSlash(text) {
    const t = text.trim();
    const m = t.match(/^\/(web|url|arbol|cmd|gh|wiki|arxiv|docs|multi|create)\b\s*([\s\S]*)$/);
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
      const res = await api('/api/tools/cmd/exec', { method: 'POST', body: JSON.stringify({ command: m.cmdPlan.command, conversation_id: state.activeId }) });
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

      // Add a user message with result and ask the model to analyze it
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
      btn.textContent = 'Stop';
      btn.classList.add('stop');
      // While a request is pending, show a working message instead of the input placeholder.
      const prompt = $('prompt');
      if (prompt) prompt.placeholder = 'Waiting in queue...';
    } else {
      btn.textContent = 'Send';
      btn.classList.remove('stop');
      const prompt = $('prompt');
      if (prompt) prompt.placeholder = 'Write a message... (Enter to send, Shift+Enter for a new line)';
    }
  }

  async function onSendClick() {
    if (state.generating) {
      // Stop: abort fetch
      if (state.abortController) state.abortController.abort();
      return;
    }
    const text = $('prompt').value.trim();
    if (!text) return;
    // If in auto mode and not a slash command, but searchMode forces a specific mode, run investigation then ask model
    const slash = parseSlash(text);
    if (!slash && state.searchMode && state.searchMode !== 'auto') {
      $('prompt').value = '';
      autoGrow();
      followLatestOutput();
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
    followLatestOutput();
    state.messages.push({ role: 'user', content: text });
    renderMessages();

    // Local slash tools: /web /url /arbol /cmd
    const slash = parseSlash(text);
    if (slash) {
      if (slash.cmd === 'create') {
        await sendToModel(true, false);
        return;
      }
      if (slash.cmd === 'cmd') {
        // Show plan card directly (no model call needed)
        try {
          const planRes = await api('/api/tools/cmd/plan', { method: 'POST', body: JSON.stringify({ command: slash.arg }) });
          state.messages.push({ role: 'assistant', content: 'I prepared a command. Confirm it before running it.', cmdPlan: planRes });
          renderMessages();
          await persistActiveConversation();
        } catch (e) {
          state.messages.push({ role: 'assistant', content: `Error preparing command: ${e.message || e}` });
          renderMessages();
        }
        return;
      }

      // For slash tools: run LIVE investigation, then send the enriched message to the model.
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

  async function sendToModel(persistAfter = true, autoTools = true) {
    // Build messages payload (only role/content) for THIS chat only.
    const targetChatId = state.activeId;
    state.currentStreamChatId = targetChatId;
    const payloadMessages = state.messages
      .filter(m => m.role === 'user' || m.role === 'assistant')
      .map(m => ({ role: m.role, content: m.content || '' }));

    const lastUser = [...state.messages].reverse().find(message => message.role === 'user');
    const task = classifyTask(lastUser && lastUser.content);
    const assistantMsg = {
      role: 'assistant',
      content: '',
      reasoning: '',
      reasoningStreaming: false,
      streaming: true,
      activityKind: task.kind,
      activityStatus: task.status,
    };
    state.messages.push(assistantMsg);
    renderMessages();

    setGenerating(true);
    setStatus(task.status, 'thinking');
    state.abortController = new AbortController();

    let gotAny = false;
    try {
      const res = await fetch('/api/chat', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          messages: payloadMessages,
          think: !!state.think,
          auto_tools: autoTools,
          conversation_id: targetChatId,
          search_mode: state.searchMode || 'auto',
        }),
        signal: state.abortController.signal,
      });

      if (!res.ok) {
        const txt = await res.text();
        throw new Error(txt || `HTTP ${res.status}`);
      }

      assistantMsg.activityStatus = 'Esperando la respuesta de la IA local…';
      setStatus(assistantMsg.activityStatus, 'thinking');
      updateLastAssistantInDOM();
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
        assistantMsg.cancelled = true;
        if (!assistantMsg.content && !assistantMsg.reasoning) {
          assistantMsg.content = '_Generation stopped._';
        } else {
          assistantMsg.content += '\n\n_[Generation stopped]_';
        }
      } else {
        assistantMsg.failed = true;
        assistantMsg.content = (assistantMsg.content ? assistantMsg.content + '\n\n' : '') + `Error: ${e.message || e}`;
      }
    } finally {
      assistantMsg.reasoningStreaming = false;
      assistantMsg.streaming = false;
      const sameChat = targetChatId === state.activeId;
      if (state.currentStreamChatId === targetChatId) state.currentStreamChatId = null;
      if (sameChat) {
        setGenerating(false);
        state.abortController = null;
        setStatus('Ready');
        updateLastAssistantInDOM();
        if (persistAfter) await persistActiveConversation();
        if (assistantMsg.completed && !assistantMsg.failed && !assistantMsg.cancelled) {
          notifyResponseFinished(targetChatId);
        }
      }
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
        if (text) {
          assistantMsg.activityStatus = localizeActivity(text, assistantMsg.activityKind);
          setStatus(assistantMsg.activityStatus, data.phase === 'thinking' ? 'thinking' : (data.phase === 'search' || data.phase === 'reading' ? 'research' : ''));
          updateLastAssistantInDOM();
        }
        break;
      }
      case 'delta': {
        const chunk = data.content || '';
        if (chunk) {
          if (!assistantMsg.content) {
            assistantMsg.activityStatus = assistantMsg.activityKind === 'coding'
              ? 'Escribiendo código y explicación…'
              : 'Redactando la respuesta…';
            setStatus(assistantMsg.activityStatus, 'thinking');
          }
          assistantMsg.content += chunk;
          updateLastAssistantInDOM();
        }
        break;
      }
      case 'reasoning': {
        const chunk = data.content || '';
        if (chunk) {
          assistantMsg.activityStatus = 'Organizando el razonamiento…';
          setStatus(assistantMsg.activityStatus, 'thinking');
          assistantMsg.reasoning = (assistantMsg.reasoning || '') + chunk;
          assistantMsg.reasoningStreaming = true;
          updateLastAssistantInDOM();
        }
        break;
      }
      case 'usage': {
        if (data.usage) updateTokenStats(data.usage, state.currentStreamChatId);
        break;
      }
      case 'tool': {
        if (data.plan) {
          assistantMsg.cmdPlan = data.plan;
          if (!assistantMsg.content) assistantMsg.content = 'The assistant proposed a command. Review it before execution.';
          updateLastAssistantInDOM();
          break;
        }
        // tool status from backend tool-calling loop
        const name = data.name || data.tool || 'tool';
        const status = data.status || '';
        if (status === 'running') {
          const activity = toolActivity(name, 'running', data.query || data.url);
          assistantMsg.activityStatus = activity;
          setStatus(activity, 'research');
          assistantMsg._toolLive = assistantMsg._toolLive || { kind: name, query: data.query || '', status: activity, steps: [], sources: [], items: [], done:false };
          assistantMsg._toolLive.status = activity;
          if (data.query) assistantMsg._toolLive.query = data.query;
          if (data.url) assistantMsg._toolLive.steps.push({ message: `Opening: ${name}`, url: data.url, phase: 'search' });
          assistantMsg.investigation = assistantMsg._toolLive;
        } else if (status === 'done') {
          assistantMsg.activityStatus = toolActivity(name, 'done');
          setStatus(assistantMsg.activityStatus, 'research');
          if (assistantMsg._toolLive) {
            assistantMsg._toolLive.status = assistantMsg.activityStatus;
            assistantMsg._toolLive.done = true;
            assistantMsg._toolLive.result = data.result || '';
          }
          if (name === 'workspace_write' || name === 'workspace_list') refreshWorkspace();
        }
        updateLastAssistantInDOM();
        break;
      }
      case 'meta': {
        if (data.note) {
          assistantMsg.activityStatus = data.note.startsWith('Workspace ready:')
            ? 'Workspace listo; preparando la respuesta…'
            : localizeActivity(data.note, assistantMsg.activityKind);
          setStatus(assistantMsg.activityStatus);
        }
        if (data.note && data.note.startsWith('Workspace ready:')) {
          state.workspaceAvailable = true;
          $('workspaceFileCount').textContent = 'Workspace';
          updateWorkspaceButton();
          setWorkspacePanel(true, false);
          refreshWorkspace();
          assistantMsg.investigation = {
            kind: 'workspace',
            status: data.note,
            steps: [],
            sources: [],
            items: [],
            done: true,
          };
        }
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
        assistantMsg.failed = true;
        assistantMsg.activityStatus = 'La respuesta encontró un error.';
        setStatus(assistantMsg.activityStatus, 'error');
        assistantMsg.content += (assistantMsg.content ? '\n\n' : '') + `Error: ${msg}`;
        updateLastAssistantInDOM();
        break;
      }
      case 'done': {
        if (data.usage) updateTokenStats(data.usage, state.currentStreamChatId);
        assistantMsg.completed = !data.error && data.ok !== false;
        if (data.error || data.ok === false) assistantMsg.failed = true;
        assistantMsg.activityStatus = '';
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
      if (state.slashItems.length && e.key === 'ArrowDown') {
        e.preventDefault();
        state.slashIndex = (state.slashIndex + 1) % state.slashItems.length;
        updateSlashMenu();
        return;
      }
      if (state.slashItems.length && e.key === 'ArrowUp') {
        e.preventDefault();
        state.slashIndex = (state.slashIndex - 1 + state.slashItems.length) % state.slashItems.length;
        updateSlashMenu();
        return;
      }
      if (state.slashItems.length && (e.key === 'Tab' || (e.key === 'Enter' && !e.shiftKey))) {
        e.preventDefault();
        selectSlashCommand(state.slashIndex);
        return;
      }
      if (e.key === 'Escape' && state.slashItems.length) {
        state.slashItems = [];
        $('slashMenu').classList.add('hidden');
        $('prompt').setAttribute('aria-expanded', 'false');
        return;
      }
      if (e.key === 'Enter' && !e.shiftKey) {
        e.preventDefault();
        onSendClick();
      }
    });
    $('prompt').addEventListener('input', () => {
      state.slashIndex = 0;
      autoGrow();
      updateSlashMenu();
    });
    $('toggleThinking').addEventListener('click', () => toggleUiPreference('showReasoning'));
    $('toggleActivity').addEventListener('click', () => toggleUiPreference('showActivity'));
    $('toggleNotifications').addEventListener('click', toggleDesktopNotifications);
    $('chat').addEventListener('scroll', handleChatScroll, { passive: true });
    $('jumpToLatest').addEventListener('click', followLatestOutput);

    $('newChatBtn').addEventListener('click', createNewChat);

    // Sidebar toggle
    const toggleSidebar = () => {
      const app = document.getElementById('app');
      if (app) app.classList.toggle('sidebar-hidden');
    };
    $('toggleSidebar').addEventListener('click', toggleSidebar);
    $('sidebarCloseBtn').addEventListener('click', toggleSidebar);
    $('toggleWorkspace').addEventListener('click', () => setWorkspacePanel(!state.workspaceOpen));
    $('closeWorkspaceBtn').addEventListener('click', () => setWorkspacePanel(false, false));
    $('refreshWorkspaceBtn').addEventListener('click', refreshWorkspace);

    // Config modal open/close
    const openConfig = () => { $('configModal').classList.remove('hidden'); };
    const closeConfig = () => { $('configModal').classList.add('hidden'); };
    $('openConfigBtn').addEventListener('click', openConfig);
    $('activeProfileBtn').addEventListener('click', () => {
      openConfig();
      const list = $('profileList');
      if (list) list.scrollIntoView({ block: 'nearest' });
    });
    $('closeConfigBtn').addEventListener('click', closeConfig);
    $('configBackdrop').addEventListener('click', closeConfig);
    $('openLogsFromConfig').addEventListener('click', async () => {
      closeConfig();
      const logsModal = $('logsModal');
      logsModal.classList.remove('hidden');
      await refreshLogs();
    });

    // Config field bindings
    $('apiUrl').addEventListener('change', async () => {
      try { await saveConfig({ api_url: $('apiUrl').value.trim() }); refreshHealth(); } catch {}
    });
    $('libraryPath').addEventListener('change', async () => {
      try { await saveConfig({ library_path: $('libraryPath').value.trim() }); } catch {}
    });
    $('searchMode').addEventListener('change', async () => {
      try { await saveConfig({ search_mode: $('searchMode').value }); } catch {}
    });
    $('reasoningMode').addEventListener('change', async () => {
      try { await saveConfig({ reasoning_mode: $('reasoningMode').value }); } catch {}
    });

    // Assistant / profile management
    $('profileName').addEventListener('input', updateAvatarPreview);
    $('profileAvatar').addEventListener('input', updateAvatarPreview);

    $('profileAvatarFile').addEventListener('change', (ev) => {
      const file = ev.target.files && ev.target.files[0];
      ev.target.value = '';
      if (!file) return;
      if (!file.type.startsWith('image/')) { setStatus('Please choose an image file'); return; }
      if (file.size > 5 * 1024 * 1024) { setStatus('Image must be smaller than 5 MB'); return; }
      const reader = new FileReader();
      reader.onload = () => {
        const img = new Image();
        img.onload = () => {
          const size = 128;
          const canvas = document.createElement('canvas');
          canvas.width = size;
          canvas.height = size;
          const ctx = canvas.getContext('2d');
          const side = Math.min(img.width, img.height);
          ctx.drawImage(img, (img.width - side) / 2, (img.height - side) / 2, side, side, 0, 0, size, size);
          $('profileAvatar').value = canvas.toDataURL('image/jpeg', 0.82);
          updateAvatarPreview();
          setStatus('Photo ready — click Save assistant to apply');
        };
        img.onerror = () => setStatus('Could not read that image');
        img.src = reader.result;
      };
      reader.readAsDataURL(file);
    });

    $('clearAvatarBtn').addEventListener('click', () => {
      $('profileAvatar').value = '';
      updateAvatarPreview();
      setStatus('Photo removed — click Save assistant to apply');
    });

    $('saveProfileBtn').addEventListener('click', async () => {
      if (!state.config) return;
      const name = $('profileName').value.trim();
      const prompt = $('profilePrompt').value.trim();
      const avatar = validateAvatar($('profileAvatar').value);
      if (!name || !prompt) { setStatus('Name and prompt required'); return; }
      if (avatar === null) { setStatus('Photo must be an emoji, an image URL, or an uploaded image'); return; }
      const profiles = JSON.parse(JSON.stringify(state.config.system_profiles || []));
      const editing = state.editingProfileName;
      const idx = profiles.findIndex(p => p.name === editing);
      if (idx >= 0) {
        if (profiles.some((p, i) => i !== idx && p.name === name)) { setStatus('An assistant with that name already exists'); return; }
        profiles[idx] = { name, prompt, avatar: avatar || null };
      } else {
        if (profiles.some(p => p.name === name)) { setStatus('An assistant with that name already exists'); return; }
        profiles.push({ name, prompt, avatar: avatar || null });
      }
      try {
        await saveConfig({ system_profiles: profiles, system_profile: name });
        state.editingProfileName = name;
        syncProfileEditor();
        syncProfileUI();
        setStatus('Assistant saved');
      } catch (e) { setStatus('Error saving assistant'); }
    });

    $('newProfileBtn').addEventListener('click', () => {
      if (!state.config) return;
      state.editingProfileName = '';
      $('profileName').value = '';
      $('profilePrompt').value = 'You are a local assistant. Answer with precision and do not invent sources.';
      $('profileAvatar').value = '';
      updateAvatarPreview();
      renderProfileList();
      setStatus('Enter a name, prompt, and optional photo, then Save assistant');
      $('profileName').focus();
    });

    $('delProfileBtn').addEventListener('click', async () => {
      if (!state.config) return;
      const profiles = JSON.parse(JSON.stringify(state.config.system_profiles || []));
      if (profiles.length <= 1) { setStatus('At least one assistant is required'); return; }
      const target = state.editingProfileName || state.config.system_profile;
      const idx = profiles.findIndex(p => p.name === target);
      if (idx < 0) return;
      if (!confirm(`Delete assistant "${target}"?`)) return;
      profiles.splice(idx, 1);
      const next = profiles[0].name;
      try {
        await saveConfig({ system_profiles: profiles, system_profile: next });
        state.editingProfileName = next;
        syncProfileEditor();
        syncProfileUI();
        setStatus('Assistant deleted');
      } catch (e) { setStatus('Error deleting assistant'); }
    });

    // Logs modal
    const logsModal = $('logsModal');
    const openLogs = async () => { logsModal.classList.remove('hidden'); await refreshLogs(); };
    const closeLogs = () => logsModal.classList.add('hidden');
    $('btnLogs').addEventListener('click', openLogs);
    $('closeLogsBtn').addEventListener('click', closeLogs);
    $('logsBackdrop').addEventListener('click', closeLogs);
    $('refreshLogsBtn').addEventListener('click', refreshLogs);
  }

  async function refreshLogs() {
    try {
      const data = await api('/api/logs');
      const items = data.items || [];
      if (!items.length) { $('logsPre').textContent = '(no logs)'; return; }
      // Logs are split by chat: group them per chat_id.
      const groups = [];
      const byChat = new Map();
      for (const it of items) {
        const cid = it.chat_id || '(unknown)';
        if (!byChat.has(cid)) { byChat.set(cid, []); groups.push(cid); }
        byChat.get(cid).push(it);
      }
      const parts = [];
      for (const cid of groups) {
        parts.push(`--- Chat: ${cid} ---`);
        const lines = byChat.get(cid).slice(-80).map((it, i) => {
          const ts = it.ts ? new Date(it.ts * 1000).toLocaleTimeString() : '';
          return `#${i+1} [${ts}] ${it.kind || 'log'}\n${JSON.stringify(it, null, 2)}`;
        });
        parts.push(lines.join('\n'));
      }
      $('logsPre').textContent = parts.join('\n\n-----------------------------\n\n');
      $('logsPre').scrollTop = $('logsPre').scrollHeight;
    } catch (e) {
      $('logsPre').textContent = 'Error loading logs: ' + (e.message || e);
    }
  }

  async function init() {
    try {
      state.showReasoning = localStorage.getItem('ichatty.showReasoning') !== 'false';
      state.showActivity = localStorage.getItem('ichatty.showActivity') !== 'false';
    } catch {}
    updateVisibilityButtons();
    initializeNotifications();
    if (window.innerWidth <= 860) $('app').classList.add('sidebar-hidden');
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
    msgObj.investigation = msgObj.investigation || { kind, query: arg, status: 'Preparando la investigación…', steps: [], sources: [], items: [] };
    msgObj.investigation.status = 'Preparando la investigación…';
    const taskKind = classifyTask(arg).kind;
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
          const msg = localizeActivity(evt.data.message || 'Working...', taskKind);
          msgObj.investigation.status = msg;
          msgObj.investigation.steps.push({ message: msg, url: evt.data.url || null, phase: evt.data.phase || '' });
          setStatus(msg, 'research');
          renderMessages();
        } else if (evt.event === 'results') {
          msgObj.investigation.items = evt.data.items || [];
          renderMessages();
        } else if (evt.event === 'source') {
          msgObj.investigation.sources.push(evt.data);
          renderMessages();
        } else if (evt.event === 'source_error') {
          msgObj.investigation.steps.push({ message: `Error al leer ${evt.data.url || ''}: ${evt.data.error || ''}`, url: evt.data.url || null, phase: 'error' });
          renderMessages();
        } else if (evt.event === 'error') {
          throw new Error(evt.data.message || 'Research error');
        } else if (evt.event === 'done') {
          finalResult = evt.data;
          msgObj.investigation.status = 'Investigación terminada.';
          msgObj.investigation.done = true;
          setStatus('Investigación terminada.');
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