'use strict';

/* ---------------------------------------------------------------------- */
/* Constants, state and small helpers                                     */
/* ---------------------------------------------------------------------- */

const STORAGE = {
  theme: 'personalAgent.theme',
  token: 'personalAgent.token',
  view: 'personalAgent.view',
  agent: 'personalAgent.agent',
  conversation: 'personalAgent.conversation',
};

const VIEWS = ['dashboard', 'chat', 'tasks', 'agents', 'memories', 'knowledge', 'profile', 'settings'];

const VIEW_META = {
  dashboard: { title: 'Dashboard', subtitle: 'Overview of your agent, memory and work' },
  chat: { title: 'Chat', subtitle: 'Talk to your personal agent and its tools' },
  tasks: { title: 'Tasks', subtitle: 'Plan, prioritise and drag work across the board' },
  agents: { title: 'Agents', subtitle: 'Specialised assistants and the tools they can use' },
  memories: { title: 'Memories', subtitle: 'Durable facts, preferences and goals' },
  knowledge: { title: 'Knowledge', subtitle: 'Your local Markdown Second Brain' },
  profile: { title: 'Profile', subtitle: 'Personal context shared with the agent' },
  settings: { title: 'Settings', subtitle: 'Runtime, provider and browser session' },
};

const TASK_STATUS_LABELS = {
  todo: 'To do',
  doing: 'Doing',
  done: 'Done',
  cancelled: 'Cancelled',
};

const MEMORY_KIND_LABELS = {
  fact: 'Fact',
  preference: 'Preference',
  event: 'Event',
  note: 'Note',
  goal: 'Goal',
  profile: 'Profile',
};

const PRIORITY_LABELS = { 1: 'Low', 2: 'Medium', 3: 'High' };

function storageGet(key) {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function storageSet(key, value) {
  try {
    if (value === null || value === undefined) {
      localStorage.removeItem(key);
    } else {
      localStorage.setItem(key, value);
    }
  } catch {
    /* localStorage can be unavailable in hardened browser modes. */
  }
}

const state = {
  view: 'dashboard',
  lastRenderedView: null,
  conversations: [],
  conversationId: storageGet(STORAGE.conversation),
  currentConversation: null,
  agents: [],
  tools: [],
  agentId: storageGet(STORAGE.agent),
  stats: null,
  profile: null,
  settings: null,
  health: null,
  tasks: [],
  memories: [],
  memoryQuery: '',
  events: [],
  knowledgeQuery: '',
  knowledgeItems: [],
  knowledgeIsSearch: false,
  selectedNote: null,
  lastTrace: [],
  sending: false,
  pendingMessage: '',
  pendingSentAt: null,
  draft: '',
  chatError: '',
  sidebarOpen: false,
  sidebarCollapsed: false,
  inspectorOpen: true,
  focusChat: false,
};

let lastCompactMode = window.innerWidth <= 1180;

const $ = (selector, root = document) => root.querySelector(selector);
const $$ = (selector, root = document) => Array.from(root.querySelectorAll(selector));

function icon(name) {
  return `<svg viewBox="0 0 24 24" class="icon" aria-hidden="true"><use href="#i-${name}"></use></svg>`;
}

function escapeHtml(value) {
  return String(value ?? '').replace(/[&<>"']/g, (character) => {
    switch (character) {
      case '&': return '&amp;';
      case '<': return '&lt;';
      case '>': return '&gt;';
      case '"': return '&quot;';
      case "'": return '&#39;';
      default: return character;
    }
  });
}

function truncateText(text, max) {
  const value = String(text ?? '');
  if (value.length <= max) return value;
  return `${value.slice(0, Math.max(0, max - 1))}…`;
}

function timeAgo(value) {
  if (!value) return '';
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return String(value);
  const diff = Date.now() - date.getTime();
  if (diff >= 0 && diff < 60_000) return 'just now';
  if (diff >= 0 && diff < 3_600_000) return `${Math.floor(diff / 60_000)}m ago`;
  if (diff >= 0 && diff < 86_400_000) return `${Math.floor(diff / 3_600_000)}h ago`;
  if (diff >= 0 && diff < 7 * 86_400_000) return `${Math.floor(diff / 86_400_000)}d ago`;
  return date.toLocaleDateString([], { month: 'short', day: 'numeric' });
}

function formatTime(value) {
  if (!value) return '';
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return '';
  return date.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
}

function titleCase(value) {
  return String(value || '')
    .replace(/_/g, ' ')
    .replace(/\b\w/g, (character) => character.toUpperCase());
}

function agentById(id) {
  return (state.agents || []).find((agent) => agent.id === id) || null;
}

function agentName(id) {
  const agent = agentById(id) || agentById(state.agentId);
  return agent ? agent.name : 'Assistant';
}

function selectedAgent() {
  return agentById(state.agentId) || state.agents[0] || null;
}

function priorityBadge(priority) {
  const value = Number(priority) || 2;
  const tone = value >= 3 ? 'danger' : value === 2 ? 'warning' : '';
  return `<span class="badge ${tone}">${PRIORITY_LABELS[value] || 'Medium'}</span>`;
}

function statusBadge(status) {
  const tone = status === 'done' ? 'success' : status === 'doing' ? 'warning' : '';
  return `<span class="badge ${tone}">${TASK_STATUS_LABELS[status] || titleCase(status)}</span>`;
}

function birthSummary(profile) {
  if (!profile) return 'Not set';
  const parts = [];
  if (profile.birth_date) parts.push(profile.birth_date);
  if (profile.birth_time) parts.push(profile.birth_time);
  let result = parts.join(' ');
  if (profile.birth_place) result = result ? `${result} · ${profile.birth_place}` : profile.birth_place;
  if (profile.latitude != null && profile.longitude != null) {
    result = result ? `${result} (${profile.latitude}, ${profile.longitude})` : `${profile.latitude}, ${profile.longitude}`;
  }
  return result || 'Not set';
}

/* ---------------------------------------------------------------------- */
/* Markdown renderer — safe, intentionally small                          */
/* ---------------------------------------------------------------------- */

function inlineFormat(escapedText) {
  return escapedText
    .replace(/`([^`\n]+)`/g, '<code>$1</code>')
    .replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>')
    .replace(/\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)/g, '<a href="$2" target="_blank" rel="noopener noreferrer">$1</a>');
}

function renderMarkdownBlocks(raw) {
  const lines = String(raw ?? '').replace(/\r\n?/g, '\n').split('\n');
  const output = [];
  let paragraph = [];
  let listType = null;
  let listItems = [];
  let quoteLines = [];

  const flushParagraph = () => {
    if (!paragraph.length) return;
    output.push(`<p>${paragraph.map((line) => inlineFormat(escapeHtml(line))).join('<br>')}</p>`);
    paragraph = [];
  };
  const flushList = () => {
    if (!listType || !listItems.length) {
      listType = null;
      listItems = [];
      return;
    }
    output.push(`<${listType}>${listItems.map((item) => `<li>${inlineFormat(escapeHtml(item))}</li>`).join('')}</${listType}>`);
    listType = null;
    listItems = [];
  };
  const flushQuote = () => {
    if (!quoteLines.length) return;
    output.push(`<blockquote>${quoteLines.map((line) => inlineFormat(escapeHtml(line))).join('<br>')}</blockquote>`);
    quoteLines = [];
  };

  for (const line of lines) {
    const trimmed = line.trim();
    if (!trimmed) {
      flushParagraph();
      flushList();
      flushQuote();
      continue;
    }
    const heading = trimmed.match(/^(#{1,4})\s+(.+)$/);
    if (heading) {
      flushParagraph();
      flushList();
      flushQuote();
      const level = heading[1].length;
      output.push(`<h${level}>${inlineFormat(escapeHtml(heading[2]))}</h${level}>`);
      continue;
    }
    const unordered = line.match(/^\s*[-*]\s+(.+)$/);
    const ordered = line.match(/^\s*\d+[.)]\s+(.+)$/);
    if (unordered || ordered) {
      flushParagraph();
      flushQuote();
      const nextType = unordered ? 'ul' : 'ol';
      if (listType !== nextType) {
        flushList();
        listType = nextType;
      }
      listItems.push((unordered || ordered)[1]);
      continue;
    }
    if (/^>\s?/.test(trimmed)) {
      flushParagraph();
      flushList();
      quoteLines.push(trimmed.replace(/^>\s?/, ''));
      continue;
    }
    if (/^---+$/.test(trimmed)) {
      flushParagraph();
      flushList();
      flushQuote();
      output.push('<hr>');
      continue;
    }
    flushList();
    flushQuote();
    paragraph.push(line);
  }
  flushParagraph();
  flushList();
  flushQuote();
  return output.join('');
}

function renderMarkdown(raw) {
  const source = String(raw ?? '');
  const parts = source.split(/(```[\s\S]*?```)/g);
  return parts
    .map((part) => {
      if (part.startsWith('```')) {
        let inner = part.slice(3);
        inner = inner.replace(/^[^\n]*\n/, '');
        if (inner.endsWith('```')) inner = inner.slice(0, -3);
        inner = inner.replace(/\n$/, '');
        return `<pre><code>${escapeHtml(inner)}</code></pre>`;
      }
      return renderMarkdownBlocks(part);
    })
    .join('');
}

function stripLeadingTitle(body, title) {
  const source = String(body || '').replace(/\r\n?/g, '\n');
  const lines = source.split('\n');
  let index = 0;
  while (index < lines.length && !lines[index].trim()) index += 1;
  if (index < lines.length) {
    const match = lines[index].trim().match(/^#\s+(.+)$/);
    if (match && match[1].trim().toLowerCase() === String(title || '').trim().toLowerCase()) {
      lines.splice(0, index + 1);
      while (lines.length && !lines[0].trim()) lines.shift();
      return lines.join('\n');
    }
  }
  return source;
}

/* ---------------------------------------------------------------------- */
/* Theme, API, toasts                                                     */
/* ---------------------------------------------------------------------- */

function applyTheme(theme) {
  const value = theme === 'light' ? 'light' : 'dark';
  document.documentElement.dataset.theme = value;
  storageSet(STORAGE.theme, value);
  const button = $('#theme-toggle');
  if (button) {
    button.innerHTML = `${icon(value === 'dark' ? 'moon' : 'sun')}<span>${value === 'dark' ? 'Dark' : 'Light'}</span>`;
  }
}

function toggleTheme() {
  applyTheme(document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark');
  renderInspector();
}

async function api(path, options = {}) {
  const method = options.method || 'GET';
  const headers = {};
  let body;
  if (options.body !== undefined) {
    headers['Content-Type'] = 'application/json';
    body = JSON.stringify(options.body);
  }
  const token = storageGet(STORAGE.token);
  if (token) headers.Authorization = `Bearer ${token}`;
  let response;
  try {
    response = await fetch(path, { method, headers, body });
  } catch {
    throw new Error('Cannot reach the agent API. Is agentd running?');
  }
  const text = await response.text();
  let data = null;
  if (text) {
    try {
      data = JSON.parse(text);
    } catch {
      data = text;
    }
  }
  if (!response.ok) {
    const message = data && typeof data === 'object' && data.error && data.error.message
      ? data.error.message
      : (typeof data === 'string' && data.trim() ? data.trim() : `Request failed (${response.status})`);
    const error = new Error(message);
    error.status = response.status;
    throw error;
  }
  return data;
}

function toast(message, type = 'info') {
  const root = $('#toast-root');
  if (!root) return;
  const element = document.createElement('div');
  element.className = `toast ${type}`;
  element.textContent = String(message);
  root.appendChild(element);
  window.setTimeout(() => {
    element.style.opacity = '0';
    element.style.transform = 'translateY(4px)';
    window.setTimeout(() => element.remove(), 180);
  }, 3600);
}

function handleError(error) {
  console.error(error);
  toast(error && error.message ? error.message : String(error), 'error');
}

/* ---------------------------------------------------------------------- */
/* Data loaders                                                           */
/* ---------------------------------------------------------------------- */

async function refreshHealth() {
  state.health = await api('/api/health');
}

async function refreshTools() {
  const data = await api('/api/tools');
  state.tools = Array.isArray(data.tools) ? data.tools : [];
}

async function refreshConversations() {
  const data = await api('/api/conversations');
  state.conversations = Array.isArray(data.conversations) ? data.conversations : [];
}

async function refreshAgents() {
  const data = await api('/api/agents');
  state.agents = Array.isArray(data.agents) ? data.agents : [];
  if (!state.agentId || !state.agents.some((agent) => agent.id === state.agentId)) {
    const fallback = state.agents.find((agent) => agent.id === 'personal-assistant')
      || state.agents.find((agent) => agent.enabled)
      || state.agents[0]
      || null;
    state.agentId = fallback ? fallback.id : null;
    if (state.agentId) storageSet(STORAGE.agent, state.agentId);
  }
}

async function refreshStats() {
  state.stats = await api('/api/stats');
}

async function refreshProfile() {
  const data = await api('/api/profile');
  state.profile = data.profile || data;
}

async function refreshSettings() {
  const [settings, health] = await Promise.all([api('/api/settings'), api('/api/health')]);
  state.settings = settings;
  state.health = health;
}

async function refreshEvents() {
  const data = await api('/api/events?limit=30');
  state.events = Array.isArray(data.events) ? data.events : [];
}

async function refreshTasks() {
  const data = await api('/api/tasks');
  state.tasks = Array.isArray(data.tasks) ? data.tasks : [];
}

async function refreshMemories(query = state.memoryQuery) {
  const trimmed = String(query || '').trim();
  const data = trimmed
    ? await api(`/api/memories?q=${encodeURIComponent(trimmed)}&limit=50`)
    : await api('/api/memories');
  state.memories = Array.isArray(data.memories) ? data.memories : [];
  state.memoryQuery = trimmed;
}

async function refreshKnowledge() {
  const query = state.knowledgeQuery.trim();
  if (query) {
    const data = await api(`/api/knowledge?q=${encodeURIComponent(query)}&limit=50`);
    state.knowledgeItems = Array.isArray(data.hits) ? data.hits : [];
    state.knowledgeIsSearch = true;
  } else {
    const data = await api('/api/knowledge');
    state.knowledgeItems = Array.isArray(data.notes) ? data.notes : [];
    state.knowledgeIsSearch = false;
  }
}

async function refreshKnowledgeAndSelect() {
  await refreshKnowledge();
  const ids = state.knowledgeItems.map((item) => item.id);
  if (!ids.length) {
    state.selectedNote = null;
    return;
  }
  if (!state.selectedNote || !ids.includes(state.selectedNote.id)) {
    try {
      await loadKnowledgeNote(ids[0]);
    } catch (error) {
      console.error(error);
      state.selectedNote = null;
    }
  }
}

async function loadConversation(id) {
  const data = await api(`/api/conversations/${encodeURIComponent(id)}`);
  state.currentConversation = data.conversation;
  state.conversationId = data.conversation.id;
  storageSet(STORAGE.conversation, state.conversationId);
  if (data.conversation.agent_id) {
    state.agentId = data.conversation.agent_id;
    storageSet(STORAGE.agent, state.agentId);
  }
  return data.conversation;
}

async function loadKnowledgeNote(id) {
  const data = await api(`/api/knowledge/note?id=${encodeURIComponent(id)}`);
  state.selectedNote = data.note;
  return data.note;
}

async function refreshDashboardData() {
  await Promise.all([refreshStats(), refreshEvents(), refreshTasks(), refreshConversations()]);
}

/* ---------------------------------------------------------------------- */
/* Chrome: classes, sidebar, topbar, inspector                            */
/* ---------------------------------------------------------------------- */

function updateAppClasses() {
  const app = $('#app');
  if (!app) return;
  app.classList.toggle('sidebar-open', state.sidebarOpen);
  app.classList.toggle('sidebar-collapsed', state.sidebarCollapsed);
  app.classList.toggle('inspector-open', state.inspectorOpen);
}

function updateDrawerBackdrop() {
  const backdrop = $('#drawer-backdrop');
  if (!backdrop) return;
  const compact = window.innerWidth <= 1180;
  const show = state.sidebarOpen || (state.inspectorOpen && compact);
  backdrop.classList.toggle('show', show);
}

function renderSidebar() {
  $$('.nav-item').forEach((button) => {
    const active = button.dataset.view === state.view;
    button.classList.toggle('active', active);
    if (active) button.setAttribute('aria-current', 'page');
    else button.removeAttribute('aria-current');
  });
  const badge = $('#provider-badge');
  if (badge) {
    const provider = (state.health && state.health.provider) || 'local';
    badge.textContent = provider === 'local' || provider === 'offline' ? 'Local mode' : provider;
  }
  const list = $('#conversation-list');
  if (!list) return;
  if (!state.conversations.length) {
    list.innerHTML = '<p class="conversation-empty">No conversations yet. Start a chat to see it here.</p>';
    return;
  }
  list.innerHTML = state.conversations
    .map((conversation) => {
      const active = state.view === 'chat' && conversation.id === state.conversationId;
      return `
        <div class="conversation ${active ? 'active' : ''}">
          <button class="conversation-main" type="button" data-action="open-conversation" data-conversation-id="${escapeHtml(conversation.id)}" aria-label="Open conversation ${escapeHtml(conversation.title || 'Untitled')}">
            <span class="conversation-title">${escapeHtml(conversation.title || 'Untitled')}</span>
            <span class="conversation-preview">${escapeHtml(conversation.preview || 'No messages yet')}</span>
            <span class="conversation-meta">${timeAgo(conversation.updated_at)} · ${Number(conversation.message_count || 0)} message${Number(conversation.message_count) === 1 ? '' : 's'}</span>
          </button>
          <button class="icon-btn conv-delete" type="button" data-action="delete-conversation" data-conversation-id="${escapeHtml(conversation.id)}" title="Delete conversation" aria-label="Delete conversation ${escapeHtml(conversation.title || 'Untitled')}">${icon('x')}</button>
        </div>`;
    })
    .join('');
}

function renderTopbar() {
  const meta = VIEW_META[state.view] || VIEW_META.dashboard;
  const title = $('#view-title');
  const subtitle = $('#view-subtitle');
  if (title) title.textContent = meta.title;
  if (subtitle) subtitle.textContent = meta.subtitle;
  document.title = `${meta.title} · Personal Agent`;
}

function renderInspector() {
  const body = $('#inspector-body');
  if (!body) return;
  const profile = state.profile || {};
  const agent = selectedAgent();
  const stats = state.stats || {};
  const trace = Array.isArray(state.lastTrace) ? state.lastTrace : [];
  const traceHtml = trace.length
    ? `<ul class="inspector-trace">${trace.map((entry) => {
        const ok = entry && entry.ok;
        return `<li>${icon(ok ? 'check' : 'alert')}<span>${escapeHtml(entry && entry.name ? entry.name : 'tool')} · ${ok ? 'ok' : 'failed'}</span></li>`;
      }).join('')}</ul>`
    : '<p>No tool calls in the latest turn. Tool calls and their results are recorded here after a response.</p>';
  body.innerHTML = `
    <section class="inspector-card">
      <h3>Profile</h3>
      <dl class="detail-list">
        <dt>Name</dt><dd>${escapeHtml(profile.name || 'Not set')}</dd>
        <dt>Timezone</dt><dd>${escapeHtml(profile.timezone || 'Not set')}</dd>
        <dt>Birth</dt><dd>${escapeHtml(birthSummary(profile))}</dd>
      </dl>
      <button class="btn btn-sm" type="button" data-go-view="profile">${icon('profile')} Edit profile</button>
    </section>
    <section class="inspector-card">
      <h3>Active agent</h3>
      <p><strong>${escapeHtml(agent ? agent.name : 'No agent selected')}</strong>${agent ? `<br><span class="mono">${escapeHtml(agent.id)}</span>` : ''}</p>
      ${agent ? `<p>${escapeHtml(agent.description || 'No description')}</p><div class="chip-row">${(agent.tools || []).slice(0, 6).map((tool) => `<span class="chip">${escapeHtml(tool)}</span>`).join('')}${(agent.tools || []).length > 6 ? `<span class="chip">+${(agent.tools || []).length - 6}</span>` : ''}</div>` : ''}
    </section>
    <section class="inspector-card">
      <h3>Latest tool trace</h3>
      ${traceHtml}
    </section>
    <section class="inspector-card">
      <h3>At a glance</h3>
      <div class="inspector-stats">
        <div class="inspector-stat"><strong>${Number(stats.conversations || 0)}</strong><span>conversations</span></div>
        <div class="inspector-stat"><strong>${Number(stats.memories || 0)}</strong><span>memories</span></div>
        <div class="inspector-stat"><strong>${Number(stats.open_tasks || 0)}</strong><span>open tasks</span></div>
        <div class="inspector-stat"><strong>${Number(stats.done_tasks || 0)}</strong><span>done tasks</span></div>
      </div>
    </section>
    <section class="inspector-card">
      <h3>Quick access</h3>
      <p>Press <kbd>Ctrl</kbd> + <kbd>K</kbd> to jump anywhere, start a chat, or toggle the interface.</p>
    </section>`;
}

function renderAll() {
  updateAppClasses();
  updateDrawerBackdrop();
  renderSidebar();
  renderTopbar();
  renderView();
  renderInspector();
}

function renderView() {
  const viewEl = $('#view');
  if (!viewEl) return;
  const previousScroll = state.lastRenderedView === state.view ? viewEl.scrollTop : 0;
  viewEl.className = state.view === 'chat' ? 'view chat-view' : 'view';
  switch (state.view) {
    case 'chat':
      renderChatView();
      break;
    case 'tasks':
      renderTasksView();
      break;
    case 'agents':
      renderAgentsView();
      break;
    case 'memories':
      renderMemoriesView();
      break;
    case 'knowledge':
      renderKnowledgeView();
      break;
    case 'profile':
      renderProfileView();
      break;
    case 'settings':
      renderSettingsView();
      break;
    case 'dashboard':
    default:
      renderDashboardView();
      break;
  }
  if (state.view === 'chat') {
    scrollChatToBottom();
  } else {
    viewEl.scrollTop = previousScroll;
  }
  if (state.focusChat && state.view === 'chat') {
    const input = $('#chat-input');
    if (input && !state.sending) input.focus();
    state.focusChat = false;
  }
  state.lastRenderedView = state.view;
}

/* ---------------------------------------------------------------------- */
/* View routing                                                           */
/* ---------------------------------------------------------------------- */

async function setView(view) {
  if (!VIEWS.includes(view)) view = 'dashboard';
  const changed = state.view !== view;
  state.view = view;
  storageSet(STORAGE.view, view);
  if (window.location.hash.slice(1) !== view) {
    window.history.replaceState(null, '', `#${view}`);
  }
  try {
    switch (view) {
      case 'chat':
        if (state.conversationId) {
          try {
            await loadConversation(state.conversationId);
          } catch (error) {
            console.warn(error);
            state.conversationId = null;
            state.currentConversation = null;
            storageSet(STORAGE.conversation, null);
          }
        }
        break;
      case 'dashboard':
        await refreshDashboardData();
        break;
      case 'tasks':
        await refreshTasks();
        break;
      case 'agents':
        await refreshAgents();
        break;
      case 'memories':
        await refreshMemories();
        break;
      case 'knowledge':
        await refreshKnowledgeAndSelect();
        break;
      case 'profile':
        await refreshProfile();
        break;
      case 'settings':
        await refreshSettings();
        break;
      default:
        break;
    }
  } catch (error) {
    handleError(error);
  }
  if (changed && view === 'chat') state.focusChat = true;
  renderAll();
  closeMobilePanels();
}

function closeMobilePanels() {
  if (window.innerWidth <= 820) state.sidebarOpen = false;
  if (window.innerWidth <= 1180) state.inspectorOpen = false;
  updateAppClasses();
  updateDrawerBackdrop();
}

function toggleSidebar() {
  if (window.innerWidth <= 820) {
    state.sidebarOpen = !state.sidebarOpen;
    if (state.sidebarOpen) state.inspectorOpen = false;
  } else {
    state.sidebarCollapsed = !state.sidebarCollapsed;
  }
  updateAppClasses();
  updateDrawerBackdrop();
}

function toggleInspector() {
  state.inspectorOpen = !state.inspectorOpen;
  if (state.inspectorOpen && window.innerWidth <= 820) state.sidebarOpen = false;
  updateAppClasses();
  updateDrawerBackdrop();
  if (state.inspectorOpen) renderInspector();
}

/* ---------------------------------------------------------------------- */
/* Dashboard view                                                         */
/* ---------------------------------------------------------------------- */

function kpiCard(label, value, iconName, hint) {
  return `
    <div class="kpi-card">
      <div class="kpi-top"><span class="kpi-label">${escapeHtml(label)}</span><span class="kpi-icon">${icon(iconName)}</span></div>
      <div class="kpi-value">${Number(value || 0)}</div>
      <div class="kpi-hint">${escapeHtml(hint)}</div>
    </div>`;
}

function renderDashboardView() {
  const viewEl = $('#view');
  const stats = state.stats || {};
  const recent = state.conversations.slice(0, 5);
  const openTasks = state.tasks.filter((task) => task.status === 'todo' || task.status === 'doing').slice(0, 5);
  const events = state.events.slice(0, 6);
  const prompts = [
    { label: 'Solve an equation', prompt: 'solve x^2 - 5x + 6 = 0', hint: 'calculator' },
    { label: 'Read a birth chart', prompt: 'bazi 1992-08-08 16:49', hint: 'astrology' },
    { label: 'Search knowledge', prompt: 'knowledge: research', hint: 'second brain' },
    { label: 'Plan a task', prompt: 'todo: review my week', hint: 'tasks' },
  ];

  const recentHtml = recent.length
    ? recent.map((conversation) => `
        <button class="row-button" type="button" data-open-conversation="${escapeHtml(conversation.id)}">
          <span class="list-row">
            <span class="list-main">
              <span class="list-title">${escapeHtml(conversation.title || 'Untitled')}</span>
              <span class="list-sub">${escapeHtml(conversation.preview || 'No messages yet')}</span>
            </span>
            <span class="list-side">${timeAgo(conversation.updated_at)}</span>
          </span>
        </button>`).join('')
    : `<div class="empty-state">${icon('chat')}<h3>No conversations yet</h3><span>Ask your agent something to get started.</span><button class="btn btn-primary btn-sm" type="button" data-new-chat>${icon('plus')} New chat</button></div>`;

  const tasksHtml = openTasks.length
    ? openTasks.map((task) => `
        <div class="list-row">
          <div class="list-main">
            <div class="list-title">${escapeHtml(task.title)}</div>
            <div class="list-sub">${priorityBadge(task.priority)} ${task.due ? `<span class="chip">due ${escapeHtml(task.due)}</span>` : ''}</div>
          </div>
          <div class="list-side">${statusBadge(task.status)}</div>
        </div>`).join('')
    : `<div class="empty-state">${icon('tasks')}<h3>No open tasks</h3><span>Use “todo: …” in chat or add one from the Tasks page.</span></div>`;

  const eventsHtml = events.length
    ? events.map((event) => `
        <div class="event-row">
          <span class="event-dot"></span>
          <div class="event-body">
            <div class="event-summary">${escapeHtml(event.summary || event.kind || 'Event')}</div>
            <div class="event-meta">${escapeHtml(event.actor || 'system')} · ${timeAgo(event.created_at)}</div>
          </div>
        </div>`).join('')
    : `<div class="empty-state">${icon('clock')}<h3>No activity yet</h3><span>Actions and chats will appear here.</span></div>`;

  viewEl.innerHTML = `
    <div class="kpi-grid">
      ${kpiCard('Conversations', stats.conversations, 'chat', 'saved locally')}
      ${kpiCard('Messages', stats.messages, 'chat', 'across all chats')}
      ${kpiCard('Memories', stats.memories, 'memory', 'facts and preferences')}
      ${kpiCard('Open tasks', stats.open_tasks, 'tasks', 'todo or doing')}
      ${kpiCard('Done tasks', stats.done_tasks, 'check', 'completed')}
      ${kpiCard('Agents', stats.agents, 'agents', 'available')}
    </div>
    <div class="dashboard-grid">
      <div class="stack">
        <section class="panel">
          <div class="panel-head">
            <h3>Recent conversations</h3>
            <button class="panel-link" type="button" data-go-view="chat">Open chat ${icon('arrow-right')}</button>
          </div>
          ${recentHtml}
        </section>
        <section class="panel">
          <div class="panel-head">
            <h3>Open tasks</h3>
            <button class="panel-link" type="button" data-go-view="tasks">Open board ${icon('arrow-right')}</button>
          </div>
          ${tasksHtml}
        </section>
      </div>
      <div class="stack">
        <section class="panel">
          <div class="panel-head"><h3>Quick start</h3></div>
          <div class="quick-grid">
            ${prompts.map((item) => `<button class="quick-button" type="button" data-prompt="${escapeHtml(item.prompt)}">${escapeHtml(item.label)}<small>${escapeHtml(item.hint)}</small></button>`).join('')}
          </div>
        </section>
        <section class="panel">
          <div class="panel-head"><h3>Recent activity</h3></div>
          ${eventsHtml}
        </section>
      </div>
    </div>`;

  $$('[data-open-conversation]', viewEl).forEach((button) => {
    button.addEventListener('click', () => openConversation(button.dataset.openConversation));
  });
  $$('[data-go-view]', viewEl).forEach((button) => {
    button.addEventListener('click', () => setView(button.dataset.goView));
  });
  $$('[data-new-chat]', viewEl).forEach((button) => {
    button.addEventListener('click', () => startNewChat());
  });
  $$('[data-prompt]', viewEl).forEach((button) => {
    button.addEventListener('click', () => startChatDraft(button.dataset.prompt || ''));
  });
}

/* ---------------------------------------------------------------------- */
/* Chat view                                                              */
/* ---------------------------------------------------------------------- */

function autoGrow(textarea) {
  if (!textarea) return;
  textarea.style.height = 'auto';
  textarea.style.height = `${Math.min(textarea.scrollHeight, 180)}px`;
}

function scrollChatToBottom() {
  window.requestAnimationFrame(() => {
    const messages = $('#chat-messages');
    if (messages) messages.scrollTop = messages.scrollHeight;
  });
}

function renderTrace(trace) {
  if (!Array.isArray(trace) || trace.length === 0) return '';
  const items = trace.map((entry) => {
    const name = entry && entry.name ? entry.name : 'tool';
    const ok = entry && entry.ok;
    let inputText = '';
    if (entry && entry.input !== undefined) {
      try {
        inputText = typeof entry.input === 'string' ? entry.input : JSON.stringify(entry.input, null, 2);
      } catch {
        inputText = String(entry.input);
      }
    }
    const output = entry && (entry.output || entry.error) ? String(entry.output || entry.error) : '';
    return `
      <div class="tool-trace-item">
        <div class="tool-trace-title"><span class="badge ${ok ? 'success' : 'danger'}">${ok ? 'ok' : 'failed'}</span><span class="mono">${escapeHtml(name)}</span></div>
        ${inputText ? `<pre>${escapeHtml(truncateText(inputText, 1200))}</pre>` : ''}
        ${output ? `<pre>${escapeHtml(truncateText(output, 1800))}</pre>` : ''}
      </div>`;
  }).join('');
  const label = trace.length === 1 ? '1 tool call' : `${trace.length} tool calls`;
  return `<details class="tool-trace"><summary>${icon('tool')} ${label}</summary><div class="tool-trace-list">${items}</div></details>`;
}

function renderMessage(message, temporary = false) {
  const role = message.role || 'assistant';
  const content = message.content || '';
  const meta = message.metadata || {};
  const trace = meta.tool_calls || [];
  let author = 'You';
  let time = temporary ? formatTime(state.pendingSentAt) : formatTime(message.created_at);
  if (role === 'assistant') {
    author = agentName(message.agent);
  } else if (role === 'tool') {
    author = message.tool_name || 'Tool';
  }
  const provider = role === 'assistant' && meta.provider ? `<span class="badge">${escapeHtml(meta.provider)}</span>` : '';
  const body = role === 'assistant'
    ? `<div class="message-body markdown">${renderMarkdown(content)}</div>`
    : `<div class="message-body">${escapeHtml(content)}</div>`;
  return `
    <article class="message ${escapeHtml(role)}">
      <div class="message-meta"><span class="message-author">${escapeHtml(author)}</span>${time ? `<span>${escapeHtml(time)}</span>` : ''}${provider}</div>
      ${body}
      ${role === 'assistant' ? renderTrace(trace) : ''}
    </article>`;
}

function renderChatView() {
  const viewEl = $('#view');
  const agents = state.agents || [];
  const options = agents.length
    ? agents.map((agent) => `<option value="${escapeHtml(agent.id)}" ${agent.id === state.agentId ? 'selected' : ''}>${escapeHtml(agent.name || agent.id)}${agent.enabled === false ? ' (disabled)' : ''}</option>`).join('')
    : '<option value="">No agents</option>';
  const messages = state.currentConversation && Array.isArray(state.currentConversation.messages)
    ? state.currentConversation.messages
    : [];
  const title = state.currentConversation && state.currentConversation.title ? state.currentConversation.title : 'New conversation';
  const hasContent = messages.length > 0 || Boolean(state.pendingMessage);
  let messagesHtml;
  if (!hasContent) {
    messagesHtml = `
      <div class="chat-welcome">
        <div class="welcome-mark">${icon('memory')}</div>
        <h2>What can I help you with?</h2>
        <p>Your agent can calculate, read astrology charts, search your knowledge base, remember facts and manage tasks. It uses real tools on this machine.</p>
        <div class="suggestion-grid">
          <button class="suggestion" type="button" data-chat-prompt="solve x^2 - 5x + 6 = 0"><span>Solve x² − 5x + 6 = 0</span><small>calculator</small></button>
          <button class="suggestion" type="button" data-chat-prompt="bazi 1992-08-08 16:49"><span>Read a BaZi chart</span><small>astrology</small></button>
          <button class="suggestion" type="button" data-chat-prompt="knowledge: research"><span>Search my knowledge base</span><small>second brain</small></button>
          <button class="suggestion" type="button" data-chat-prompt="remember that I prefer concise answers"><span>Remember a preference</span><small>memory</small></button>
        </div>
      </div>`;
    if (state.chatError) {
      messagesHtml += `<div class="chat-error">${icon('alert')}<span>${escapeHtml(state.chatError)}</span></div>`;
    }
  } else {
    messagesHtml = messages.map((message) => renderMessage(message)).join('');
    if (state.pendingMessage) {
      messagesHtml += renderMessage({ role: 'user', content: state.pendingMessage, created_at: state.pendingSentAt }, true);
      messagesHtml += `
        <article class="message assistant">
          <div class="message-meta"><span class="message-author">${escapeHtml(agentName(state.agentId))}</span><span class="typing-label">working…</span></div>
          <div class="message-body"><span class="typing" aria-label="Agent is working"><span></span><span></span><span></span></span></div>
        </article>`;
    }
    if (state.chatError) {
      messagesHtml += `<div class="chat-error">${icon('alert')}<span>${escapeHtml(state.chatError)}</span></div>`;
    }
  }
  const sending = state.sending;
  const canSend = !sending && state.draft.trim().length > 0;

  viewEl.innerHTML = `
    <div class="chat-layout">
      <div class="chat-toolbar">
        <div class="field-inline">
          <label for="chat-agent-select">Agent</label>
          <select id="chat-agent-select" ${sending ? 'disabled' : ''}>${options}</select>
        </div>
        <div class="chat-toolbar-meta"><strong>${escapeHtml(title)}</strong> · ${messages.length} message${messages.length === 1 ? '' : 's'}</div>
      </div>
      <div class="messages" id="chat-messages">${messagesHtml}</div>
      <form class="composer" id="chat-form">
        <textarea id="chat-input" rows="1" placeholder="Ask your agent…" aria-label="Message" ${sending ? 'disabled' : ''}>${escapeHtml(state.draft)}</textarea>
        <button class="btn btn-primary send-btn" id="chat-send" type="submit" ${canSend ? '' : 'disabled'}>${icon('send')}<span>${sending ? 'Sending…' : 'Send'}</span></button>
      </form>
    </div>`;

  const form = $('#chat-form');
  const input = $('#chat-input');
  const sendButton = $('#chat-send');
  const agentSelect = $('#chat-agent-select');

  if (input) {
    autoGrow(input);
    input.addEventListener('input', () => {
      state.draft = input.value;
      autoGrow(input);
      if (sendButton) sendButton.disabled = state.sending || !state.draft.trim();
    });
    input.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
        event.preventDefault();
        if (!state.sending && state.draft.trim()) form.requestSubmit();
      }
    });
  }
  if (form) {
    form.addEventListener('submit', (event) => {
      event.preventDefault();
      if (state.sending) return;
      const text = state.draft.trim();
      if (text) sendChat(text);
    });
  }
  if (agentSelect) {
    agentSelect.addEventListener('change', () => {
      state.agentId = agentSelect.value || null;
      if (state.agentId) storageSet(STORAGE.agent, state.agentId);
      renderInspector();
      renderSidebar();
    });
  }
  $$('[data-chat-prompt]', viewEl).forEach((button) => {
    button.addEventListener('click', () => {
      state.draft = button.dataset.chatPrompt || '';
      if (input) {
        input.value = state.draft;
        input.focus();
        autoGrow(input);
      }
      if (sendButton) sendButton.disabled = state.sending || !state.draft.trim();
    });
  });
}

async function sendChat(text) {
  if (state.sending) return;
  const message = String(text || '').trim();
  if (!message) return;
  const previousDraft = state.draft;
  state.sending = true;
  state.pendingMessage = message;
  state.pendingSentAt = new Date().toISOString();
  state.draft = '';
  state.chatError = '';
  renderAll();
  try {
    const payload = { message, agent_id: state.agentId || undefined };
    if (state.conversationId) payload.conversation_id = state.conversationId;
    const data = await api('/api/chat', { method: 'POST', body: payload });
    state.sending = false;
    state.pendingMessage = '';
    state.conversationId = data.conversation_id;
    storageSet(STORAGE.conversation, state.conversationId);
    if (data.agent_id) {
      state.agentId = data.agent_id;
      storageSet(STORAGE.agent, state.agentId);
    }
    state.lastTrace = Array.isArray(data.tool_trace) ? data.tool_trace : [];
    try {
      await loadConversation(state.conversationId);
    } catch (error) {
      console.error(error);
    }
    await Promise.allSettled([refreshConversations(), refreshStats()]);
    state.focusChat = true;
    renderAll();
  } catch (error) {
    state.sending = false;
    state.pendingMessage = '';
    state.chatError = error && error.message ? error.message : String(error);
    state.draft = previousDraft || message;
    renderAll();
    toast(state.chatError, 'error');
  }
}

async function openConversation(id) {
  if (!id) return;
  state.conversationId = id;
  storageSet(STORAGE.conversation, id);
  state.currentConversation = null;
  state.chatError = '';
  state.draft = '';
  await setView('chat');
}

async function startNewChat(agentId = null) {
  state.conversationId = null;
  state.currentConversation = null;
  storageSet(STORAGE.conversation, null);
  state.draft = '';
  state.chatError = '';
  state.pendingMessage = '';
  if (agentId) {
    state.agentId = agentId;
    storageSet(STORAGE.agent, agentId);
  }
  state.focusChat = true;
  await setView('chat');
}

async function startChatDraft(draft) {
  state.conversationId = null;
  state.currentConversation = null;
  storageSet(STORAGE.conversation, null);
  state.draft = draft;
  state.chatError = '';
  state.focusChat = true;
  await setView('chat');
}

/* ---------------------------------------------------------------------- */
/* Tasks view                                                             */
/* ---------------------------------------------------------------------- */

function splitTags(value) {
  return String(value || '')
    .split(',')
    .map((tag) => tag.trim())
    .filter(Boolean);
}

function taskCardHtml(task) {
  const statusOptions = ['todo', 'doing', 'done', 'cancelled']
    .map((status) => `<option value="${status}" ${task.status === status ? 'selected' : ''}>${TASK_STATUS_LABELS[status]}</option>`)
    .join('');
  return `
    <article class="task-card" draggable="true" data-task-id="${escapeHtml(task.id)}">
      <div class="task-title">${escapeHtml(task.title)}</div>
      ${task.details ? `<div class="task-details">${escapeHtml(truncateText(task.details, 280))}</div>` : ''}
      <div class="task-meta">
        ${priorityBadge(task.priority)}
        ${task.due ? `<span class="chip">due ${escapeHtml(task.due)}</span>` : ''}
        ${(task.tags || []).map((tag) => `<span class="chip">${escapeHtml(tag)}</span>`).join('')}
      </div>
      <div class="task-actions">
        <select class="status-select" data-task-id="${escapeHtml(task.id)}" aria-label="Status for ${escapeHtml(task.title)}">${statusOptions}</select>
        <span class="view-actions">
          <button class="icon-btn small" type="button" data-action="edit-task" data-task-id="${escapeHtml(task.id)}" aria-label="Edit task ${escapeHtml(task.title)}" title="Edit task">${icon('edit')}</button>
          <button class="icon-btn small" type="button" data-action="delete-task" data-task-id="${escapeHtml(task.id)}" aria-label="Delete task ${escapeHtml(task.title)}" title="Delete task">${icon('trash')}</button>
        </span>
      </div>
    </article>`;
}

function renderTasksView() {
  const viewEl = $('#view');
  const columns = [
    { key: 'todo', label: 'To do' },
    { key: 'doing', label: 'Doing' },
    { key: 'done', label: 'Done' },
  ];
  const toolbar = `
    <div class="view-header">
      <div>
        <h2>Task board</h2>
        <p class="view-sub">Drag cards between columns, or use the status menu on each card. Changes are saved immediately.</p>
      </div>
      <div class="view-actions">
        <button class="btn btn-primary" type="button" data-action="new-task">${icon('plus')} New task</button>
      </div>
    </div>`;
  const board = columns.map((column) => {
    const tasks = state.tasks.filter((task) => task.status === column.key);
    return `
      <section class="board-column" data-status="${column.key}">
        <div class="board-head">
          <h3><span class="status-dot ${column.key}"></span>${escapeHtml(column.label)}<span class="badge">${tasks.length}</span></h3>
        </div>
        <div class="board-list" data-status="${column.key}">
          ${tasks.length ? tasks.map(taskCardHtml).join('') : '<div class="empty-mini">Drop tasks here</div>'}
        </div>
      </section>`;
  }).join('');
  viewEl.innerHTML = `${toolbar}<div class="board" id="task-board">${board}</div>`;

  const newTaskButton = $('[data-action="new-task"]', viewEl);
  if (newTaskButton) newTaskButton.addEventListener('click', () => openTaskDialog());

  const boardEl = $('#task-board', viewEl);
  if (!boardEl) return;

  boardEl.addEventListener('click', (event) => {
    const button = event.target.closest('[data-action]');
    if (!button) return;
    const id = button.dataset.taskId;
    const task = state.tasks.find((item) => item.id === id);
    if (button.dataset.action === 'edit-task' && task) openTaskDialog(task);
    if (button.dataset.action === 'delete-task' && task) deleteTask(task);
  });

  boardEl.addEventListener('change', (event) => {
    const select = event.target.closest('.status-select');
    if (!select) return;
    updateTaskStatus(select.dataset.taskId, select.value);
  });

  boardEl.addEventListener('dragstart', (event) => {
    const card = event.target.closest('.task-card');
    if (!card) return;
    event.dataTransfer.effectAllowed = 'move';
    event.dataTransfer.setData('text/plain', card.dataset.taskId || '');
    card.classList.add('dragging');
  });
  boardEl.addEventListener('dragend', (event) => {
    const card = event.target.closest('.task-card');
    if (card) card.classList.remove('dragging');
    $$('.board-column.drag-over', boardEl).forEach((column) => column.classList.remove('drag-over'));
  });
  boardEl.addEventListener('dragover', (event) => {
    const column = event.target.closest('.board-column');
    if (!column) return;
    event.preventDefault();
    column.classList.add('drag-over');
  });
  boardEl.addEventListener('dragleave', (event) => {
    const column = event.target.closest('.board-column');
    if (!column) return;
    if (!column.contains(event.relatedTarget)) column.classList.remove('drag-over');
  });
  boardEl.addEventListener('drop', (event) => {
    const column = event.target.closest('.board-column');
    if (!column) return;
    event.preventDefault();
    column.classList.remove('drag-over');
    const id = event.dataTransfer.getData('text/plain');
    const task = state.tasks.find((item) => item.id === id);
    const status = column.dataset.status;
    if (task && status && task.status !== status) updateTaskStatus(id, status);
  });
}

async function updateTaskStatus(id, status) {
  if (!id) return;
  try {
    await api(`/api/tasks/${encodeURIComponent(id)}`, { method: 'PUT', body: { status } });
    await Promise.all([refreshTasks(), refreshStats()]);
    renderAll();
    toast('Task moved', 'success');
  } catch (error) {
    handleError(error);
    try {
      await refreshTasks();
    } catch {
      /* keep the previous list if the refresh also fails */
    }
    renderAll();
  }
}

async function deleteTask(task) {
  if (!window.confirm(`Delete task “${task.title}”?`)) return;
  try {
    await api(`/api/tasks/${encodeURIComponent(task.id)}`, { method: 'DELETE' });
    await Promise.all([refreshTasks(), refreshStats()]);
    renderAll();
    toast('Task deleted', 'success');
  } catch (error) {
    handleError(error);
  }
}

function taskFormHtml(task = null) {
  const taskStatus = task ? task.status : 'todo';
  const priority = task ? Number(task.priority) || 2 : 2;
  const statusOptions = ['todo', 'doing', 'done', 'cancelled']
    .map((status) => `<option value="${status}" ${taskStatus === status ? 'selected' : ''}>${TASK_STATUS_LABELS[status]}</option>`)
    .join('');
  const priorityOptions = [3, 2, 1]
    .map((value) => `<option value="${value}" ${priority === value ? 'selected' : ''}>${PRIORITY_LABELS[value]}</option>`)
    .join('');
  return `
    <div class="form-grid">
      <div class="field full">
        <label for="task-title">Title</label>
        <input class="input" id="task-title" name="title" required maxlength="200" value="${escapeHtml(task ? task.title : '')}" placeholder="What needs to be done?">
      </div>
      <div class="field full">
        <label for="task-details">Details</label>
        <textarea class="input" id="task-details" name="details" rows="3" placeholder="Optional notes">${escapeHtml(task && task.details ? task.details : '')}</textarea>
      </div>
      <div class="field">
        <label for="task-status">Status</label>
        <select class="input" id="task-status" name="status">${statusOptions}</select>
      </div>
      <div class="field">
        <label for="task-priority">Priority</label>
        <select class="input" id="task-priority" name="priority">${priorityOptions}</select>
      </div>
      <div class="field">
        <label for="task-due">Due date</label>
        <input class="input" id="task-due" name="due" type="date" value="${escapeHtml(task && task.due ? String(task.due).slice(0, 10) : '')}">
      </div>
      <div class="field">
        <label for="task-tags">Tags</label>
        <input class="input" id="task-tags" name="tags" value="${escapeHtml(task ? (task.tags || []).join(', ') : '')}" placeholder="work, personal">
      </div>
    </div>`;
}

function openTaskDialog(task = null) {
  openFormDialog({
    title: task ? 'Edit task' : 'New task',
    description: 'Tasks are stored locally and can also be managed from chat.',
    bodyHtml: taskFormHtml(task),
    submitLabel: task ? 'Save changes' : 'Create task',
    onSubmit: async (formData) => {
      const body = {
        title: String(formData.get('title') || '').trim(),
        details: String(formData.get('details') || ''),
        status: String(formData.get('status') || 'todo'),
        priority: Number(formData.get('priority') || 2),
        due: String(formData.get('due') || '').trim() || null,
        tags: splitTags(formData.get('tags')),
      };
      if (task) {
        await api(`/api/tasks/${encodeURIComponent(task.id)}`, { method: 'PUT', body });
      } else {
        await api('/api/tasks', { method: 'POST', body });
      }
      await Promise.all([refreshTasks(), refreshStats()]);
      renderAll();
      toast(task ? 'Task updated' : 'Task created', 'success');
    },
  });
}

/* ---------------------------------------------------------------------- */
/* Agents view                                                            */
/* ---------------------------------------------------------------------- */

function renderAgentsView() {
  const viewEl = $('#view');
  const tools = state.tools || [];
  const cards = state.agents.length
    ? state.agents.map((agent) => {
        const initial = (agent.name || agent.id || 'A').trim().slice(0, 1).toUpperCase();
        return `
          <article class="entity-card">
            <div class="entity-card-head">
              <div class="entity-identity">
                <div class="avatar">${escapeHtml(initial)}</div>
                <div>
                  <h3 class="entity-title">${escapeHtml(agent.name || agent.id)}</h3>
                  <div class="entity-sub mono">${escapeHtml(agent.id)}</div>
                </div>
              </div>
              <span class="badge ${agent.enabled ? 'success' : 'danger'}">${agent.enabled ? 'enabled' : 'disabled'}</span>
            </div>
            <p class="entity-description">${escapeHtml(agent.description || 'No description')}</p>
            <div class="chip-row">${(agent.tools || []).map((tool) => `<span class="chip">${escapeHtml(tool)}</span>`).join('') || '<span class="chip">no tools</span>'}</div>
            <div class="card-actions">
              <button class="btn btn-primary btn-sm" type="button" data-agent-chat="${escapeHtml(agent.id)}" ${agent.enabled ? '' : 'disabled'}>${icon('chat')} Chat</button>
              <button class="btn btn-sm" type="button" data-agent-edit="${escapeHtml(agent.id)}">${icon('edit')} Edit</button>
              ${agent.id === 'personal-assistant' ? '' : `<button class="btn btn-danger btn-sm" type="button" data-agent-delete="${escapeHtml(agent.id)}">${icon('trash')} Delete</button>`}
            </div>
          </article>`;
      }).join('')
    : `<div class="empty-state">${icon('agents')}<h3>No agents</h3><span>Create one to give the system a specialised role.</span></div>`;

  viewEl.innerHTML = `
    <div class="view-header">
      <div>
        <h2>Agents</h2>
        <p class="view-sub">Each agent chooses a role, a system prompt and exactly which of the ${tools.length} tools it may call.</p>
      </div>
      <div class="view-actions">
        <button class="btn btn-primary" type="button" data-action="new-agent">${icon('plus')} New agent</button>
      </div>
    </div>
    <div class="card-grid">${cards}</div>`;

  const newAgent = $('[data-action="new-agent"]', viewEl);
  if (newAgent) newAgent.addEventListener('click', () => openAgentDialog());
  $$('[data-agent-chat]', viewEl).forEach((button) => {
    button.addEventListener('click', () => {
      const agent = agentById(button.dataset.agentChat);
      if (!agent) return;
      if (agent.enabled === false) {
        toast('This agent is disabled. Enable it before chatting.', 'error');
        return;
      }
      startNewChat(agent.id);
    });
  });
  $$('[data-agent-edit]', viewEl).forEach((button) => {
    button.addEventListener('click', () => {
      const agent = agentById(button.dataset.agentEdit);
      if (agent) openAgentDialog(agent);
    });
  });
  $$('[data-agent-delete]', viewEl).forEach((button) => {
    button.addEventListener('click', async () => {
      const agent = agentById(button.dataset.agentDelete);
      if (!agent) return;
      if (!window.confirm(`Delete agent “${agent.name}”? This cannot be undone.`)) return;
      try {
        await api(`/api/agents/${encodeURIComponent(agent.id)}`, { method: 'DELETE' });
        if (state.agentId === agent.id) {
          state.agentId = null;
          storageSet(STORAGE.agent, null);
        }
        await Promise.all([refreshAgents(), refreshStats()]);
        renderAll();
        toast('Agent deleted', 'success');
      } catch (error) {
        handleError(error);
      }
    });
  });
}

function agentFormHtml(agent = null) {
  const tools = state.tools || [];
  const selectedTools = new Set(agent ? agent.tools || [] : []);
  const categoryOrder = ['Core', 'Files', 'Commands', 'Web', 'Images', 'Interaction', 'Automation', 'Other'];
  const groups = new Map(categoryOrder.map((category) => [category, []]));
  tools.forEach((tool) => {
    const category = tool.category && groups.has(tool.category) ? tool.category : 'Other';
    groups.get(category).push(tool);
  });
  const toolGroups = categoryOrder
    .filter((category) => groups.get(category).length)
    .map((category) => `
      <div class="field full">
        <span class="field-label">${escapeHtml(category)}</span>
        <div class="checkbox-grid">
          ${groups.get(category).map((tool) => `
            <label class="checkbox-row">
              <input type="checkbox" name="tools" value="${escapeHtml(tool.name)}" ${selectedTools.has(tool.name) ? 'checked' : ''}>
              <span><strong>${escapeHtml(tool.name)}</strong><br><span class="muted">${escapeHtml(truncateText(tool.description || '', 120))}</span></span>
            </label>`).join('')}
        </div>
      </div>`)
    .join('');
  return `
    <div class="form-grid">
      ${agent ? `<div class="field full"><span class="field-label">Agent id</span><span class="mono muted">${escapeHtml(agent.id)}</span></div>` : `
      <div class="field full">
        <label for="agent-id">Agent id <span class="muted">(optional)</span></label>
        <input class="input mono" id="agent-id" name="id" placeholder="e.g. writing-coach" pattern="[A-Za-z0-9._-]{1,64}">
        <span class="field-hint">Letters, digits, dots, dashes and underscores. Leave empty to derive an id from the name.</span>
      </div>`}
      <div class="field">
        <label for="agent-name">Name</label>
        <input class="input" id="agent-name" name="name" required maxlength="120" value="${escapeHtml(agent ? agent.name : '')}" placeholder="Research partner">
      </div>
      <div class="field">
        <label for="agent-model">Model <span class="muted">(optional)</span></label>
        <input class="input" id="agent-model" name="model" value="${escapeHtml(agent && agent.model ? agent.model : '')}" placeholder="use provider default">
      </div>
      <div class="field full">
        <label for="agent-description">Description</label>
        <input class="input" id="agent-description" name="description" value="${escapeHtml(agent ? agent.description : '')}" placeholder="What is this agent for?">
      </div>
      <div class="field full">
        <label for="agent-prompt">System prompt</label>
        <textarea class="input" id="agent-prompt" name="system_prompt" rows="5" placeholder="Instructions for the model…">${escapeHtml(agent ? agent.system_prompt : '')}</textarea>
        <span class="field-hint">Used by remote LLM providers. In local mode, tools are selected automatically by intent.</span>
      </div>
      <div class="field full"><span class="field-label">Allowed tools</span></div>
      ${toolGroups || '<div class="field full"><span class="field-hint">No tools available.</span></div>'}
      <label class="checkbox-row full">
        <input type="checkbox" name="enabled" ${!agent || agent.enabled ? 'checked' : ''}>
        <span><strong>Enabled</strong><br><span class="muted">Disabled agents stay in the list but cannot be selected for chat.</span></span>
      </label>
    </div>`;
}

function openAgentDialog(agent = null) {
  openFormDialog({
    title: agent ? 'Edit agent' : 'New agent',
    description: agent
      ? 'Changes apply to future turns. Built-in agents can be edited except that the default personal-assistant cannot be deleted.'
      : 'Define a focused role and choose the tools it may call.',
    bodyHtml: agentFormHtml(agent),
    submitLabel: agent ? 'Save changes' : 'Create agent',
    onSubmit: async (formData) => {
      const body = {
        name: String(formData.get('name') || '').trim(),
        description: String(formData.get('description') || ''),
        system_prompt: String(formData.get('system_prompt') || ''),
        tools: formData.getAll('tools').map(String),
        enabled: Boolean(formData.get('enabled')),
        model: String(formData.get('model') || '').trim() || null,
      };
      if (agent) {
        await api(`/api/agents/${encodeURIComponent(agent.id)}`, { method: 'PUT', body });
      } else {
        const id = String(formData.get('id') || '').trim();
        if (id) body.id = id;
        await api('/api/agents', { method: 'POST', body });
      }
      await Promise.all([refreshAgents(), refreshStats()]);
      renderAll();
      toast(agent ? 'Agent updated' : 'Agent created', 'success');
    },
  });
}

/* ---------------------------------------------------------------------- */
/* Memories view                                                          */
/* ---------------------------------------------------------------------- */

function renderMemoriesView() {
  const viewEl = $('#view');
  const memories = state.memories || [];
  const list = memories.length
    ? memories.map((memory) => {
        const importance = Number(memory.importance) || 3;
        return `
          <article class="memory-card">
            <div class="memory-top">
              <div class="memory-meta">
                <span class="badge accent">${escapeHtml(MEMORY_KIND_LABELS[memory.kind] || titleCase(memory.kind))}</span>
                <span class="badge">${icon('star')} ${importance}/5</span>
                ${memory.source ? `<span class="badge">${escapeHtml(memory.source)}</span>` : ''}
                ${memory.archived ? '<span class="badge warning">archived</span>' : ''}
              </div>
              <div class="view-actions">
                <button class="icon-btn small" type="button" data-memory-edit="${escapeHtml(memory.id)}" title="Edit memory" aria-label="Edit memory">${icon('edit')}</button>
                <button class="icon-btn small" type="button" data-memory-delete="${escapeHtml(memory.id)}" title="Delete memory" aria-label="Delete memory">${icon('trash')}</button>
              </div>
            </div>
            <p class="memory-content">${escapeHtml(memory.content)}</p>
            ${(memory.tags || []).length ? `<div class="chip-row">${memory.tags.map((tag) => `<span class="chip">${escapeHtml(tag)}</span>`).join('')}</div>` : ''}
            <div class="memory-meta"><span>saved ${timeAgo(memory.created_at)}</span>${memory.updated_at && memory.updated_at !== memory.created_at ? `<span>· updated ${timeAgo(memory.updated_at)}</span>` : ''}</div>
          </article>`;
      }).join('')
    : `<div class="empty-state">${icon('memory')}<h3>${state.memoryQuery ? 'No memories matched' : 'No memories yet'}</h3><span>${state.memoryQuery ? 'Try a different search, or add a memory.' : 'Tell the agent what to remember, or add one here.'}</span></div>`;
  viewEl.innerHTML = `
    <div class="view-header">
      <div>
        <h2>Memories</h2>
        <p class="view-sub">Durable personal context the agent can retrieve later. Search is keyword- and importance-ranked.</p>
      </div>
      <div class="view-actions">
        <button class="btn btn-primary" type="button" data-action="new-memory">${icon('plus')} New memory</button>
      </div>
    </div>
    <div class="toolbar">
      <form class="search-form" id="memory-search-form" role="search">
        <input class="input" id="memory-search-input" type="search" placeholder="Search memories…" aria-label="Search memories" value="${escapeHtml(state.memoryQuery)}">
        <button class="btn" type="submit">${icon('search')} Search</button>
        ${state.memoryQuery ? `<button class="btn btn-ghost" type="button" id="memory-search-clear">Clear</button>` : ''}
      </form>
      <span class="muted">${memories.length} result${memories.length === 1 ? '' : 's'}${state.memoryQuery ? ` for “${escapeHtml(state.memoryQuery)}”` : ''}</span>
    </div>
    <div class="memory-list">${list}</div>`;

  const newMemory = $('[data-action="new-memory"]', viewEl);
  if (newMemory) newMemory.addEventListener('click', () => openMemoryDialog());
  const searchForm = $('#memory-search-form', viewEl);
  if (searchForm) {
    searchForm.addEventListener('submit', async (event) => {
      event.preventDefault();
      const input = $('#memory-search-input', viewEl);
      state.memoryQuery = input ? input.value.trim() : '';
      try {
        await refreshMemories(state.memoryQuery);
        renderAll();
      } catch (error) {
        handleError(error);
      }
    });
  }
  const clear = $('#memory-search-clear', viewEl);
  if (clear) {
    clear.addEventListener('click', async () => {
      state.memoryQuery = '';
      try {
        await refreshMemories('');
        renderAll();
      } catch (error) {
        handleError(error);
      }
    });
  }
  $$('[data-memory-edit]', viewEl).forEach((button) => {
    button.addEventListener('click', () => {
      const memory = state.memories.find((item) => item.id === button.dataset.memoryEdit);
      if (memory) openMemoryDialog(memory);
    });
  });
  $$('[data-memory-delete]', viewEl).forEach((button) => {
    button.addEventListener('click', async () => {
      const memory = state.memories.find((item) => item.id === button.dataset.memoryDelete);
      if (!memory) return;
      if (!window.confirm('Delete this memory? This cannot be undone.')) return;
      try {
        await api(`/api/memories/${encodeURIComponent(memory.id)}`, { method: 'DELETE' });
        await Promise.all([refreshMemories(state.memoryQuery), refreshStats()]);
        renderAll();
        toast('Memory deleted', 'success');
      } catch (error) {
        handleError(error);
      }
    });
  });
}

function memoryFormHtml(memory = null) {
  const kind = memory ? memory.kind : 'fact';
  const importance = memory ? Number(memory.importance) || 3 : 3;
  const kindOptions = Object.keys(MEMORY_KIND_LABELS)
    .map((value) => `<option value="${value}" ${kind === value ? 'selected' : ''}>${MEMORY_KIND_LABELS[value]}</option>`)
    .join('');
  const importanceOptions = [5, 4, 3, 2, 1]
    .map((value) => `<option value="${value}" ${importance === value ? 'selected' : ''}>${value} — ${value >= 4 ? 'High' : value === 3 ? 'Normal' : 'Low'}</option>`)
    .join('');
  return `
    <div class="form-grid">
      <div class="field full">
        <label for="memory-content">Memory</label>
        <textarea class="input" id="memory-content" name="content" rows="4" required placeholder="e.g. I prefer concise answers in Thai">${escapeHtml(memory ? memory.content : '')}</textarea>
      </div>
      <div class="field">
        <label for="memory-kind">Kind</label>
        <select class="input" id="memory-kind" name="kind">${kindOptions}</select>
      </div>
      <div class="field">
        <label for="memory-importance">Importance</label>
        <select class="input" id="memory-importance" name="importance">${importanceOptions}</select>
      </div>
      <div class="field full">
        <label for="memory-tags">Tags</label>
        <input class="input" id="memory-tags" name="tags" value="${escapeHtml(memory ? (memory.tags || []).join(', ') : '')}" placeholder="preference, style">
      </div>
    </div>`;
}

function openMemoryDialog(memory = null) {
  openFormDialog({
    title: memory ? 'Edit memory' : 'New memory',
    description: 'Memories are recalled automatically by keyword when they are relevant to a chat.',
    bodyHtml: memoryFormHtml(memory),
    submitLabel: memory ? 'Save changes' : 'Save memory',
    onSubmit: async (formData) => {
      const body = {
        content: String(formData.get('content') || '').trim(),
        kind: String(formData.get('kind') || 'fact'),
        importance: Number(formData.get('importance') || 3),
        tags: splitTags(formData.get('tags')),
      };
      if (memory) {
        await api(`/api/memories/${encodeURIComponent(memory.id)}`, { method: 'PUT', body });
      } else {
        await api('/api/memories', { method: 'POST', body });
      }
      await Promise.all([refreshMemories(state.memoryQuery), refreshStats()]);
      renderAll();
      toast(memory ? 'Memory updated' : 'Memory saved', 'success');
    },
  });
}

/* ---------------------------------------------------------------------- */
/* Knowledge view                                                         */
/* ---------------------------------------------------------------------- */

function renderKnowledgeView() {
  const viewEl = $('#view');
  const items = state.knowledgeItems || [];
  const results = items.length
    ? items.map((item) => {
        const description = item.snippet || item.description || '';
        const active = state.selectedNote && state.selectedNote.id === item.id;
        return `
          <button class="knowledge-result ${active ? 'active' : ''}" type="button" data-note-id="${escapeHtml(item.id)}">
            <span class="memory-meta"><span class="badge accent">${escapeHtml(titleCase(item.category))}</span>${item.status ? `<span class="badge">${escapeHtml(item.status)}</span>` : ''}${item.score != null ? `<span class="badge">${Number(item.score).toFixed(1)}</span>` : ''}</span>
            <span class="knowledge-title">${escapeHtml(item.title || item.id)}</span>
            <span class="knowledge-desc">${escapeHtml(truncateText(description, 180))}</span>
            <span class="mono muted">${escapeHtml(item.id)}</span>
          </button>`;
      }).join('')
    : `<div class="empty-state">${icon('knowledge')}<h3>${state.knowledgeQuery ? 'No notes matched' : 'No notes yet'}</h3><span>${state.knowledgeQuery ? 'Try a different phrase, or use filters like category:prompt.' : 'Add Markdown notes under brain/ and refresh this view.'}</span></div>`;

  const note = state.selectedNote;
  const preview = note
    ? `
      <div class="note-preview">
        <div class="note-preview-head">
          <div>
            <h2>${escapeHtml(note.title || note.id)}</h2>
            <div class="note-meta">
              <span class="badge accent">${escapeHtml(titleCase(note.category))}</span>
              ${note.status ? `<span class="badge">${escapeHtml(note.status)}</span>` : ''}
              <span class="mono">${escapeHtml(note.id)}</span>
            </div>
          </div>
        </div>
        ${(note.tags || []).length ? `<div class="chip-row">${note.tags.map((tag) => `<span class="chip">${escapeHtml(tag)}</span>`).join('')}</div>` : ''}
        <div class="markdown">${renderMarkdown(stripLeadingTitle(note.body || '', note.title || note.id))}</div>
      </div>`
    : `<div class="note-preview"><div class="empty-state">${icon('knowledge')}<h3>Choose a note</h3><span>Select a result to read its Markdown content here.</span></div></div>`;

  viewEl.innerHTML = `
    <div class="view-header">
      <div>
        <h2>Knowledge</h2>
        <p class="view-sub">A local Markdown Second Brain for prompts, agents, skills and tools. Search supports category:, tag:, status: and quoted phrases.</p>
      </div>
    </div>
    <div class="toolbar">
      <form class="search-form" id="knowledge-search-form" role="search">
        <input class="input" id="knowledge-search-input" type="search" placeholder="Search notes, e.g. category:prompt research" aria-label="Search knowledge" value="${escapeHtml(state.knowledgeQuery)}">
        <button class="btn" type="submit">${icon('search')} Search</button>
        ${state.knowledgeQuery ? '<button class="btn btn-ghost" type="button" id="knowledge-search-clear">Clear</button>' : ''}
      </form>
      <span class="muted">${items.length} note${items.length === 1 ? '' : 's'}${state.knowledgeQuery ? ` for “${escapeHtml(state.knowledgeQuery)}”` : ''}</span>
    </div>
    <div class="knowledge-layout">
      <div class="knowledge-results">${results}</div>
      ${preview}
    </div>`;

  const searchForm = $('#knowledge-search-form', viewEl);
  if (searchForm) {
    searchForm.addEventListener('submit', async (event) => {
      event.preventDefault();
      const input = $('#knowledge-search-input', viewEl);
      state.knowledgeQuery = input ? input.value.trim() : '';
      try {
        await refreshKnowledgeAndSelect();
        renderAll();
      } catch (error) {
        handleError(error);
      }
    });
  }
  const clear = $('#knowledge-search-clear', viewEl);
  if (clear) {
    clear.addEventListener('click', async () => {
      state.knowledgeQuery = '';
      try {
        await refreshKnowledgeAndSelect();
        renderAll();
      } catch (error) {
        handleError(error);
      }
    });
  }
  $$('[data-note-id]', viewEl).forEach((button) => {
    button.addEventListener('click', async () => {
      try {
        await loadKnowledgeNote(button.dataset.noteId);
        renderAll();
      } catch (error) {
        handleError(error);
      }
    });
  });
}

/* ---------------------------------------------------------------------- */
/* Profile view                                                           */
/* ---------------------------------------------------------------------- */

function renderProfileView() {
  const viewEl = $('#view');
  const profile = state.profile || {};
  const preferences = profile.preferences && typeof profile.preferences === 'object'
    ? Object.entries(profile.preferences)
    : [];
  const preferenceRows = preferences.length
    ? preferences.map(([key, value]) => `<div class="info-row"><dt>${escapeHtml(key)}</dt><dd>${escapeHtml(value)}</dd></div>`).join('')
    : '<div class="info-row"><dt>Preferences</dt><dd>None yet</dd></div>';
  viewEl.innerHTML = `
    <div class="view-header">
      <div>
        <h2>Profile</h2>
        <p class="view-sub">Birth data and coordinates are used as defaults for astrology tools; timezone is also used by the time tool.</p>
      </div>
    </div>
    <form class="form-panel" id="profile-form">
      <div class="form-grid">
        <div class="field">
          <label for="profile-name">Name</label>
          <input class="input" id="profile-name" name="name" value="${escapeHtml(profile.name || '')}" autocomplete="name" placeholder="How should the agent address you?">
        </div>
        <div class="field">
          <label for="profile-timezone">Timezone</label>
          <input class="input" id="profile-timezone" name="timezone" required value="${escapeHtml(profile.timezone || '')}" placeholder="+07:00 or Asia/Bangkok">
          <span class="field-hint">Fixed offset or a supported IANA name. DST is not modelled by the astrology engines.</span>
        </div>
        <div class="field">
          <label for="profile-locale">Locale</label>
          <input class="input" id="profile-locale" name="locale" value="${escapeHtml(profile.locale || '')}" placeholder="th">
        </div>
        <div class="field">
          <label for="profile-birth-date">Birth date</label>
          <input class="input" id="profile-birth-date" name="birth_date" value="${escapeHtml(profile.birth_date || '')}" placeholder="1992-08-08">
        </div>
        <div class="field">
          <label for="profile-birth-time">Birth time</label>
          <input class="input" id="profile-birth-time" name="birth_time" value="${escapeHtml(profile.birth_time || '')}" placeholder="16:49">
        </div>
        <div class="field">
          <label for="profile-birth-place">Birth place</label>
          <input class="input" id="profile-birth-place" name="birth_place" value="${escapeHtml(profile.birth_place || '')}" placeholder="Yala, Thailand">
        </div>
        <div class="field">
          <label for="profile-latitude">Latitude</label>
          <input class="input" id="profile-latitude" name="latitude" type="number" step="any" value="${profile.latitude != null ? escapeHtml(profile.latitude) : ''}" placeholder="6.5411">
        </div>
        <div class="field">
          <label for="profile-longitude">Longitude</label>
          <input class="input" id="profile-longitude" name="longitude" type="number" step="any" value="${profile.longitude != null ? escapeHtml(profile.longitude) : ''}" placeholder="101.2804">
        </div>
        <div class="field full">
          <label for="profile-bio">Bio</label>
          <textarea class="input" id="profile-bio" name="bio" rows="4" placeholder="Anything the agent should know about you…">${escapeHtml(profile.bio || '')}</textarea>
        </div>
      </div>
      <div class="form-actions">
        <button class="btn btn-primary" type="submit">${icon('check')} Save profile</button>
      </div>
    </form>
    <section class="panel" style="margin-top: 16px">
      <div class="panel-head"><h3>Preferences</h3></div>
      <dl class="info-list">${preferenceRows}</dl>
      <p class="field-hint">Preferences can be updated through <span class="mono">PUT /api/profile</span> or by asking the agent to remember a preference.</p>
    </section>`;

  const form = $('#profile-form', viewEl);
  if (form) {
    form.addEventListener('submit', async (event) => {
      event.preventDefault();
      const button = form.querySelector('button[type="submit"]');
      if (button) button.disabled = true;
      const formData = new FormData(form);
      const numberOrNull = (field) => {
        const raw = String(formData.get(field) || '').trim();
        if (!raw) return null;
        const number = Number(raw);
        return Number.isFinite(number) ? number : null;
      };
      const textOrNull = (field) => {
        const raw = String(formData.get(field) || '').trim();
        return raw || null;
      };
      const body = {
        name: String(formData.get('name') || '').trim(),
        timezone: String(formData.get('timezone') || '').trim(),
        locale: String(formData.get('locale') || '').trim(),
        birth_date: textOrNull('birth_date'),
        birth_time: textOrNull('birth_time'),
        birth_place: textOrNull('birth_place'),
        latitude: numberOrNull('latitude'),
        longitude: numberOrNull('longitude'),
        bio: String(formData.get('bio') || ''),
      };
      try {
        const data = await api('/api/profile', { method: 'PUT', body });
        state.profile = data.profile || data;
        await Promise.allSettled([refreshStats(), refreshHealth()]);
        renderAll();
        toast('Profile saved', 'success');
      } catch (error) {
        handleError(error);
        if (button) button.disabled = false;
      }
    });
  }
}

/* ---------------------------------------------------------------------- */
/* Settings view                                                          */
/* ---------------------------------------------------------------------- */

function renderSettingsView() {
  const viewEl = $('#view');
  const settings = state.settings || {};
  const health = state.health || {};
  const tokenStored = Boolean(storageGet(STORAGE.token));
  viewEl.innerHTML = `
    <div class="view-header">
      <div>
        <h2>Settings</h2>
        <p class="view-sub">Provider configuration is read from the environment when agentd starts. This page shows the active runtime and stores an optional browser-side API token.</p>
      </div>
      <div class="view-actions">
        <button class="btn" type="button" id="settings-refresh">${icon('refresh')} Refresh</button>
      </div>
    </div>
    <div class="settings-grid">
      <section class="panel">
        <div class="panel-head"><h3>Runtime</h3></div>
        <dl class="info-list">
          <div class="info-row"><dt>Status</dt><dd><span class="badge success">${escapeHtml(health.status || 'unknown')}</span></dd></div>
          <div class="info-row"><dt>Version</dt><dd>${escapeHtml(health.version || settings.version || 'unknown')}</dd></div>
          <div class="info-row"><dt>Provider</dt><dd>${escapeHtml(settings.provider || health.provider || 'local')}</dd></div>
          <div class="info-row"><dt>Model</dt><dd>${escapeHtml(settings.model || 'provider default')}</dd></div>
          <div class="info-row"><dt>Max tool steps</dt><dd>${escapeHtml(String(settings.max_tool_steps ?? '—'))}</dd></div>
          <div class="info-row"><dt>Data directory</dt><dd class="mono">${escapeHtml(settings.data_directory || '—')}</dd></div>
          <div class="info-row"><dt>Workspace</dt><dd class="mono">${escapeHtml(settings.workspace || '—')}</dd></div>
        </dl>
      </section>
      <section class="panel">
        <div class="panel-head"><h3>Browser session</h3></div>
        <div class="field">
          <label for="settings-token">API token <span class="muted">(optional)</span></label>
          <input class="input" id="settings-token" type="password" autocomplete="off" placeholder="${tokenStored ? 'A token is stored in this browser' : 'PERSONAL_AGENT_API_TOKEN'}">
          <span class="field-hint">Only needed when agentd is started with PERSONAL_AGENT_API_TOKEN. It is kept in this browser's localStorage and sent as a Bearer token.</span>
        </div>
        <div class="view-actions" style="margin-top: 12px">
          <button class="btn btn-primary" type="button" id="settings-save-token">Save token</button>
          <button class="btn btn-ghost" type="button" id="settings-clear-token" ${tokenStored ? '' : 'disabled'}>Clear token</button>
        </div>
        <div class="panel-head" style="margin-top: 18px"><h3>Appearance</h3></div>
        <button class="btn" type="button" id="settings-theme">${icon(document.documentElement.dataset.theme === 'light' ? 'sun' : 'moon')} Toggle dark / light theme</button>
      </section>
      <section class="panel">
        <div class="panel-head"><h3>Remote provider recipes</h3></div>
        <p class="view-sub" style="margin-bottom: 10px">Set these environment variables before starting agentd, then restart it. Remote providers use curl and OpenAI-compatible tool calling.</p>
        <pre class="code-block">$env:PERSONAL_AGENT_PROVIDER = "deepseek"
$env:DEEPSEEK_API_KEY = "sk-..."
personal-agent</pre>
        <pre class="code-block" style="margin-top: 8px">$env:PERSONAL_AGENT_PROVIDER = "ollama"
$env:PERSONAL_AGENT_BASE_URL = "http://127.0.0.1:11434/v1"
$env:PERSONAL_AGENT_MODEL = "llama3.1"
agentd --port 8787</pre>
      </section>
    </div>`;

  const refresh = $('#settings-refresh', viewEl);
  if (refresh) refresh.addEventListener('click', async () => {
    try {
      await refreshSettings();
      renderAll();
      toast('Runtime refreshed', 'success');
    } catch (error) {
      handleError(error);
    }
  });
  const saveToken = $('#settings-save-token', viewEl);
  if (saveToken) saveToken.addEventListener('click', async () => {
    const input = $('#settings-token', viewEl);
    const token = input ? input.value.trim() : '';
    if (!token) {
      toast('Enter a token first, or use Clear token.', 'error');
      return;
    }
    storageSet(STORAGE.token, token);
    if (input) input.value = '';
    try {
      await refreshHealth();
      await Promise.allSettled([refreshConversations(), refreshAgents(), refreshTools(), refreshStats(), refreshProfile()]);
      await setView('settings');
      toast('Token saved', 'success');
    } catch (error) {
      handleError(error);
    }
  });
  const clearToken = $('#settings-clear-token', viewEl);
  if (clearToken) clearToken.addEventListener('click', () => {
    storageSet(STORAGE.token, null);
    renderAll();
    toast('Token cleared', 'success');
  });
  const theme = $('#settings-theme', viewEl);
  if (theme) theme.addEventListener('click', () => {
    toggleTheme();
    renderAll();
  });
}

/* ---------------------------------------------------------------------- */
/* Dialogs and forms                                                      */
/* ---------------------------------------------------------------------- */

function openFormDialog({ title, description = '', bodyHtml, submitLabel = 'Save', onSubmit }) {
  const root = $('#modal-root');
  if (!root) return null;
  const dialog = document.createElement('dialog');
  dialog.className = 'modal-dialog';
  dialog.innerHTML = `
    <form class="modal-form">
      <div class="modal-head">
        <h2>${escapeHtml(title)}</h2>
        <button class="icon-btn" type="button" data-dialog-close aria-label="Close dialog">${icon('x')}</button>
      </div>
      ${description ? `<p class="modal-desc">${escapeHtml(description)}</p>` : ''}
      <div class="modal-body">${bodyHtml}</div>
      <p class="form-error" hidden></p>
      <div class="modal-actions">
        <button class="btn btn-ghost" type="button" data-dialog-close>Cancel</button>
        <button class="btn btn-primary" type="submit" data-submit>${escapeHtml(submitLabel)}</button>
      </div>
    </form>`;
  root.appendChild(dialog);
  dialog.addEventListener('close', () => dialog.remove());
  dialog.addEventListener('click', (event) => {
    if (event.target === dialog) dialog.close();
  });
  $$('[data-dialog-close]', dialog).forEach((button) => {
    button.addEventListener('click', () => dialog.close());
  });
  const form = $('form', dialog);
  const errorElement = $('.form-error', dialog);
  const submitButton = $('[data-submit]', dialog);
  form.addEventListener('submit', async (event) => {
    event.preventDefault();
    if (!form.reportValidity()) return;
    errorElement.hidden = true;
    submitButton.disabled = true;
    const originalLabel = submitButton.textContent;
    submitButton.textContent = 'Saving…';
    try {
      await onSubmit(new FormData(form), form);
      dialog.close();
    } catch (error) {
      errorElement.textContent = error && error.message ? error.message : String(error);
      errorElement.hidden = false;
      submitButton.disabled = false;
      submitButton.textContent = originalLabel;
    }
  });
  dialog.showModal();
  const firstField = $('input:not([type="hidden"]):not([type="checkbox"]), textarea, select', dialog);
  if (firstField) window.setTimeout(() => firstField.focus(), 0);
  return dialog;
}

/* ---------------------------------------------------------------------- */
/* Command palette                                                        */
/* ---------------------------------------------------------------------- */

function buildPaletteCommands() {
  const commands = [
    { label: 'New chat', hint: 'Start a fresh conversation', icon: 'plus', run: () => startNewChat() },
    ...VIEWS.map((view) => ({
      label: `Go to ${VIEW_META[view].title}`,
      hint: VIEW_META[view].subtitle,
      icon: view === 'dashboard' ? 'dashboard' : view,
      run: () => setView(view),
    })),
    { label: 'Toggle dark / light theme', hint: 'Appearance', icon: 'sun', run: () => toggleTheme() },
    { label: 'Toggle inspector', hint: 'Context panel', icon: 'inspector', run: () => toggleInspector() },
  ];
  (state.conversations || []).slice(0, 8).forEach((conversation) => {
    commands.push({
      label: `Open conversation: ${conversation.title || 'Untitled'}`,
      hint: timeAgo(conversation.updated_at),
      icon: 'chat',
      run: () => openConversation(conversation.id),
    });
  });
  (state.agents || []).filter((agent) => agent.enabled !== false).forEach((agent) => {
    commands.push({
      label: `Chat with ${agent.name}`,
      hint: agent.description || agent.id,
      icon: 'agents',
      run: () => startNewChat(agent.id),
    });
  });
  return commands;
}

function openPalette() {
  const root = $('#palette-root');
  if (!root || root.querySelector('dialog[open]')) return;
  const commands = buildPaletteCommands();
  const dialog = document.createElement('dialog');
  dialog.className = 'palette-dialog';
  dialog.innerHTML = `
    <div class="palette-input-wrap">
      ${icon('search')}
      <input class="palette-input" id="palette-input" type="text" placeholder="Type a command or search…" autocomplete="off" aria-label="Command palette search">
      <span class="palette-hint">Esc to close</span>
    </div>
    <div class="palette-list" id="palette-list"></div>`;
  root.appendChild(dialog);
  dialog.addEventListener('close', () => dialog.remove());
  dialog.addEventListener('click', (event) => {
    if (event.target === dialog) dialog.close();
  });
  const input = $('#palette-input', dialog);
  const list = $('#palette-list', dialog);
  let filtered = commands.slice();
  let selected = 0;

  const renderList = () => {
    if (!filtered.length) {
      list.innerHTML = '<div class="palette-empty">No matching commands</div>';
      return;
    }
    list.innerHTML = filtered.map((command, index) => `
      <button class="palette-item ${index === selected ? 'active' : ''}" type="button" data-palette-index="${index}">
        <span class="palette-item-main">${icon(command.icon)}<span>${escapeHtml(command.label)}</span></span>
        <span class="muted">${escapeHtml(command.hint || '')}</span>
      </button>`).join('');
    $$('[data-palette-index]', list).forEach((button) => {
      button.addEventListener('click', () => {
        const command = filtered[Number(button.dataset.paletteIndex)];
        dialog.close();
        if (command) command.run();
      });
    });
  };
  const filter = () => {
    const query = input.value.trim().toLowerCase();
    filtered = commands.filter((command) => `${command.label} ${command.hint || ''}`.toLowerCase().includes(query));
    selected = 0;
    renderList();
  };
  input.addEventListener('input', filter);
  input.addEventListener('keydown', (event) => {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      if (filtered.length) {
        selected = (selected + 1) % filtered.length;
        renderList();
      }
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      if (filtered.length) {
        selected = (selected - 1 + filtered.length) % filtered.length;
        renderList();
      }
    } else if (event.key === 'Enter') {
      event.preventDefault();
      const command = filtered[selected];
      if (command) {
        dialog.close();
        command.run();
      }
    }
  });
  renderList();
  dialog.showModal();
  window.setTimeout(() => input.focus(), 0);
}

/* ---------------------------------------------------------------------- */
/* Static event wiring                                                    */
/* ---------------------------------------------------------------------- */

function wireStaticEvents() {
  $$('.nav-item').forEach((button) => {
    button.addEventListener('click', () => setView(button.dataset.view));
  });
  const newChat = $('#new-chat-btn');
  if (newChat) newChat.addEventListener('click', () => startNewChat());
  const theme = $('#theme-toggle');
  if (theme) theme.addEventListener('click', toggleTheme);
  const sidebarToggle = $('#sidebar-toggle');
  if (sidebarToggle) sidebarToggle.addEventListener('click', toggleSidebar);
  const inspectorToggle = $('#inspector-toggle');
  if (inspectorToggle) inspectorToggle.addEventListener('click', toggleInspector);
  const inspectorClose = $('#inspector-close');
  if (inspectorClose) inspectorClose.addEventListener('click', () => {
    state.inspectorOpen = false;
    updateAppClasses();
    updateDrawerBackdrop();
  });
  const backdrop = $('#drawer-backdrop');
  if (backdrop) backdrop.addEventListener('click', () => {
    state.sidebarOpen = false;
    if (window.innerWidth <= 1180) state.inspectorOpen = false;
    updateAppClasses();
    updateDrawerBackdrop();
  });
  const commandTrigger = $('#command-trigger');
  if (commandTrigger) commandTrigger.addEventListener('click', openPalette);
  const refreshButton = $('#refresh-conversations');
  if (refreshButton) refreshButton.addEventListener('click', async () => {
    try {
      await refreshConversations();
      renderSidebar();
      toast('Conversations refreshed', 'success');
    } catch (error) {
      handleError(error);
    }
  });
  const conversationList = $('#conversation-list');
  if (conversationList) conversationList.addEventListener('click', async (event) => {
    const button = event.target.closest('[data-action]');
    if (!button) return;
    const id = button.dataset.conversationId;
    if (!id) return;
    if (button.dataset.action === 'open-conversation') {
      await openConversation(id);
    } else if (button.dataset.action === 'delete-conversation') {
      const conversation = state.conversations.find((item) => item.id === id);
      if (!conversation) return;
      if (!window.confirm(`Delete conversation “${conversation.title || 'Untitled'}”?`)) return;
      try {
        await api(`/api/conversations/${encodeURIComponent(id)}`, { method: 'DELETE' });
        if (state.conversationId === id) {
          state.conversationId = null;
          state.currentConversation = null;
          storageSet(STORAGE.conversation, null);
        }
        await Promise.all([refreshConversations(), refreshStats()]);
        renderAll();
        toast('Conversation deleted', 'success');
      } catch (error) {
        handleError(error);
      }
    }
  });
  const inspector = $('#inspector');
  if (inspector) inspector.addEventListener('click', (event) => {
    const button = event.target.closest('[data-go-view]');
    if (button) setView(button.dataset.goView);
  });
  window.addEventListener('hashchange', () => {
    const view = window.location.hash.slice(1);
    if (VIEWS.includes(view) && view !== state.view) setView(view);
  });
  document.addEventListener('keydown', (event) => {
    const modifier = event.ctrlKey || event.metaKey;
    if (modifier && event.key.toLowerCase() === 'k') {
      if (document.querySelector('dialog[open]')) return;
      event.preventDefault();
      openPalette();
    }
    if (event.key === 'Escape' && !document.querySelector('dialog[open]')) {
      if (state.sidebarOpen || (window.innerWidth <= 1180 && state.inspectorOpen)) {
        state.sidebarOpen = false;
        if (window.innerWidth <= 1180) state.inspectorOpen = false;
        updateAppClasses();
        updateDrawerBackdrop();
      }
    }
  });
  window.addEventListener('resize', () => {
    const nowCompact = window.innerWidth <= 1180;
    if (nowCompact !== lastCompactMode) {
      state.inspectorOpen = !nowCompact;
      lastCompactMode = nowCompact;
    }
    if (window.innerWidth > 820) state.sidebarOpen = false;
    updateAppClasses();
    updateDrawerBackdrop();
  });
}

/* ---------------------------------------------------------------------- */
/* Boot                                                                   */
/* ---------------------------------------------------------------------- */

async function init() {
  applyTheme(storageGet(STORAGE.theme) || 'dark');
  if (window.innerWidth <= 1180) state.inspectorOpen = false;
  wireStaticEvents();
  try {
    await Promise.all([
      refreshHealth(),
      refreshConversations(),
      refreshAgents(),
      refreshTools(),
      refreshStats(),
      refreshProfile(),
    ]);
  } catch (error) {
    handleError(error);
  }
  if (state.conversationId && !state.conversations.some((conversation) => conversation.id === state.conversationId)) {
    state.conversationId = null;
    state.currentConversation = null;
    storageSet(STORAGE.conversation, null);
  }
  const savedView = storageGet(STORAGE.view);
  const hashView = window.location.hash.slice(1);
  const initialView = VIEWS.includes(hashView) ? hashView : (VIEWS.includes(savedView) ? savedView : 'dashboard');
  await setView(initialView);
}

document.addEventListener('DOMContentLoaded', init);
