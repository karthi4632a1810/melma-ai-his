import { renderMarkdown } from "./markdown.js";

const STORAGE_KEY = "melma.conversations.v1";
const PREFS_KEY = "melma.prefs.v1";
const MOBILE_BREAKPOINT = 820;

const $ = (id) => document.getElementById(id);

const els = {
  appShell: $("app-shell"),
  sidebar: $("sidebar"),
  sidebarBackdrop: $("sidebar-backdrop"),
  sidebarToggleBtn: $("sidebar-toggle-btn"),
  sidebarCloseBtn: $("sidebar-close-btn"),
  brandHome: $("brand-home"),
  newChatBtn: $("new-chat-btn"),
  searchInput: $("search-input"),
  chatList: $("chat-list"),
  sidebarStatusBtn: $("sidebar-status-btn"),
  sidebarStatusDot: $("sidebar-status-dot"),
  sidebarStatusText: $("sidebar-status-text"),
  exportChatBtn: $("export-chat-btn"),
  topbar: document.querySelector(".topbar"),
  chatTitle: $("chat-title"),
  routeTrigger: $("route-trigger"),
  routeDot: $("route-dot"),
  routeLabel: $("route-label"),
  themeToggleBtn: $("theme-toggle-btn"),
  routePanel: $("route-panel"),
  routeOptions: $("route-options"),
  freeaiModelSection: $("freeai-model-section"),
  freeaiModelSelect: $("freeai-model-select"),
  healthCheckBtn: $("health-check-btn"),
  healthList: $("health-list"),
  chatViewport: $("chat-viewport"),
  emptyState: $("empty-state"),
  starterGrid: $("starter-grid"),
  messages: $("messages"),
  scrollBottomBtn: $("scroll-bottom-btn"),
  composerForm: $("composer-form"),
  messageInput: $("message-input"),
  sendBtn: $("send-btn"),
  stopBtn: $("stop-btn"),
  confirmDialog: $("confirm-dialog"),
  confirmTitle: $("confirm-title"),
  confirmBody: $("confirm-body"),
  confirmOkBtn: $("confirm-ok-btn"),
  toast: $("toast"),
};

function createId(prefix = "id") {
  if (crypto?.randomUUID) return `${prefix}-${crypto.randomUUID().slice(0, 12)}`;
  return `${prefix}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`;
}

function loadJson(key, fallback) {
  try {
    const raw = localStorage.getItem(key);
    return raw ? JSON.parse(raw) : fallback;
  } catch {
    return fallback;
  }
}

function saveJson(key, value) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    showToast("Could not save chat history (storage full).");
  }
}

const defaultPrefs = {
  theme: window.matchMedia?.("(prefers-color-scheme: dark)").matches ? "dark" : "light",
  route: "auto",
  freeaiModel: "auto/coding:free",
  sidebarCollapsed: false,
};

const state = {
  conversations: loadJson(STORAGE_KEY, []),
  activeChatId: null,
  prefs: { ...defaultPrefs, ...loadJson(PREFS_KEY, {}) },
  providers: [
    { id: "freeai", name: "Free AI", role: "Primary", model: "auto/coding:free", configured: true },
    { id: "groq", name: "Groq", role: "Fallback 1", model: "openai/gpt-oss-120b", configured: true },
    { id: "gemini", name: "Gemini", role: "Fallback 2", model: "gemini-3.5-flash-lite", configured: true },
  ],
  health: {},
  isGenerating: false,
  abortController: null,
  streamingMsgId: null,
  activeStatusText: "",
  searchQuery: "",
  editingMsgId: null,
  autoFollow: true,
  renderRaf: null,
  toastTimer: null,
};

if (state.conversations.length > 0) {
  state.activeChatId = state.conversations[0].id;
}

function getActiveChat() {
  return state.conversations.find((c) => c.id === state.activeChatId) || null;
}

function persistChats() {
  saveJson(STORAGE_KEY, state.conversations);
}

function persistPrefs() {
  saveJson(PREFS_KEY, state.prefs);
}

function showToast(text) {
  if (state.toastTimer) clearTimeout(state.toastTimer);
  els.toast.textContent = text;
  els.toast.hidden = false;
  state.toastTimer = setTimeout(() => {
    els.toast.hidden = true;
  }, 2400);
}

function applyTheme() {
  document.documentElement.dataset.theme = state.prefs.theme;
}

function applySidebarState() {
  const isMobile = window.innerWidth <= MOBILE_BREAKPOINT;
  if (isMobile) {
    els.appShell.classList.remove("sidebar-collapsed");
    els.sidebarBackdrop.hidden = !els.appShell.classList.contains("mobile-sidebar-open");
    els.sidebarToggleBtn.setAttribute(
      "aria-expanded",
      String(els.appShell.classList.contains("mobile-sidebar-open"))
    );
  } else {
    els.appShell.classList.remove("mobile-sidebar-open");
    els.sidebarBackdrop.hidden = true;
    els.appShell.classList.toggle("sidebar-collapsed", Boolean(state.prefs.sidebarCollapsed));
    els.sidebarToggleBtn.setAttribute("aria-expanded", String(!state.prefs.sidebarCollapsed));
  }
}

function closeMobileSidebar() {
  els.appShell.classList.remove("mobile-sidebar-open");
  els.sidebarBackdrop.hidden = true;
  if (window.innerWidth <= MOBILE_BREAKPOINT) {
    els.sidebarToggleBtn.setAttribute("aria-expanded", "false");
  }
}

function updateComposerState() {
  const hasText = els.messageInput.value.trim().length > 0;
  els.sendBtn.disabled = state.isGenerating || !hasText;
  els.sendBtn.hidden = state.isGenerating;
  els.stopBtn.hidden = !state.isGenerating;

  // Fallback textarea auto-sizing for browsers without field-sizing: content.
  if (typeof CSS === "undefined" || !CSS.supports?.("field-sizing", "content")) {
    els.messageInput.style.height = "auto";
    els.messageInput.style.height = `${Math.min(200, Math.max(24, els.messageInput.scrollHeight))}px`;
  }
}

function updateRouteUI() {
  const route = state.prefs.route;
  const labels = {
    auto: "Auto route",
    freeai: "Free AI",
    groq: "Groq",
    gemini: "Gemini",
  };
  els.routeLabel.textContent = labels[route] || "Auto route";
  els.routeDot.dataset.provider = route;
  els.freeaiModelSelect.value = state.prefs.freeaiModel;
  els.freeaiModelSection.hidden = route === "groq" || route === "gemini";

  if (route === "auto") {
    els.sidebarStatusDot.dataset.provider = "freeai";
    els.sidebarStatusText.textContent = "Free AI, Groq, Gemini";
  } else {
    const p = state.providers.find((x) => x.id === route);
    els.sidebarStatusDot.dataset.provider = route;
    els.sidebarStatusText.textContent = p ? `${p.name} pinned` : route;
  }

  renderRouteOptions();
  renderHealthList();
}

function renderRouteOptions() {
  const options = [
    {
      id: "auto",
      title: "Auto failover",
      desc: "Free AI first, then Groq, then Gemini",
      dot: "freeai",
    },
    ...state.providers.map((p) => ({
      id: p.id,
      title: p.name,
      desc: p.id === "freeai" ? state.prefs.freeaiModel : p.model,
      dot: p.id,
    })),
  ];

  const frag = document.createDocumentFragment();
  for (const opt of options) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "route-option";
    btn.setAttribute("role", "radio");
    btn.setAttribute("aria-checked", String(state.prefs.route === opt.id));
    btn.addEventListener("click", () => {
      state.prefs.route = opt.id;
      persistPrefs();
      updateRouteUI();
    });

    const dot = document.createElement("span");
    dot.className = "status-dot route-option-dot";
    dot.dataset.provider = opt.dot;

    const body = document.createElement("span");
    body.className = "route-option-body";

    const title = document.createElement("span");
    title.className = "route-option-title";
    title.textContent = opt.title;

    const desc = document.createElement("span");
    desc.className = "route-option-desc";
    desc.textContent = opt.desc;

    body.append(title, desc);
    btn.append(dot, body);
    frag.append(btn);
  }
  els.routeOptions.replaceChildren(frag);
}

function renderHealthList() {
  const frag = document.createDocumentFragment();
  for (const p of state.providers) {
    const li = document.createElement("li");
    li.className = "health-row";

    const left = document.createElement("div");
    left.className = "health-row-left";

    const check = state.health[p.id];
    const dot = document.createElement("span");
    dot.className = "status-dot";
    if (check) {
      dot.dataset.provider = check.ok ? "ok" : "error";
    } else {
      dot.dataset.provider = p.configured ? p.id : "error";
    }

    const name = document.createElement("span");
    name.className = "health-row-name";
    name.textContent = p.name;

    const model = document.createElement("span");
    model.className = "health-row-model";
    model.textContent = p.id === "freeai" ? state.prefs.freeaiModel : p.model;

    left.append(dot, name, model);

    const status = document.createElement("span");
    status.className = "health-row-status";
    if (check === "loading") {
      status.textContent = "Checking";
    } else if (check && check.ok) {
      status.classList.add("ok");
      status.textContent = `${check.latencyMs} ms`;
    } else if (check && !check.ok) {
      status.classList.add("fail");
      status.textContent = "Offline";
      status.title = check.error || "Provider check failed";
    } else {
      status.textContent = p.configured ? p.role : "No key";
    }

    li.append(left, status);
    frag.append(li);
  }
  els.healthList.replaceChildren(frag);
}

async function runHealthCheck() {
  els.healthCheckBtn.disabled = true;
  els.healthCheckBtn.textContent = "Checking";
  for (const p of state.providers) {
    state.health[p.id] = "loading";
  }
  renderHealthList();

  try {
    const res = await fetch("/api/health");
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const data = await res.json();
    for (const item of data.providers || []) {
      state.health[item.id] = item;
    }
    const okCount = (data.providers || []).filter((x) => x.ok).length;
    if (okCount === 0) {
      els.sidebarStatusDot.dataset.provider = "error";
      els.sidebarStatusText.textContent = "All providers offline";
    } else if (state.prefs.route === "auto") {
      els.sidebarStatusDot.dataset.provider = "ok";
      els.sidebarStatusText.textContent = `${okCount} of ${data.providers.length} providers ready`;
    }
  } catch {
    for (const p of state.providers) {
      state.health[p.id] = { ok: false, error: "Server unreachable" };
    }
    showToast("Could not reach the Melma server.");
  } finally {
    els.healthCheckBtn.disabled = false;
    els.healthCheckBtn.textContent = "Check now";
    renderHealthList();
  }
}

function toggleRoutePanel(force) {
  const open = typeof force === "boolean" ? force : els.routePanel.hidden;
  els.routePanel.hidden = !open;
  els.routeTrigger.setAttribute("aria-expanded", String(open));
  if (open && Object.keys(state.health).length === 0) {
    runHealthCheck();
  }
}

function dateGroupLabel(ts) {
  const now = new Date();
  const d = new Date(ts);
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const startOfThatDay = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const diffDays = Math.round((startOfToday - startOfThatDay) / 86400000);
  if (diffDays <= 0) return "Today";
  if (diffDays === 1) return "Yesterday";
  if (diffDays <= 7) return "Previous 7 days";
  return "Older";
}

function renderSidebar() {
  const q = state.searchQuery.trim().toLowerCase();
  const filtered = state.conversations
    .slice()
    .sort((a, b) => b.updatedAt - a.updatedAt)
    .filter((chat) => {
      if (!q) return true;
      if (chat.title.toLowerCase().includes(q)) return true;
      return chat.messages.some((m) => m.content.toLowerCase().includes(q));
    });

  const frag = document.createDocumentFragment();
  if (filtered.length === 0) {
    const empty = document.createElement("div");
    empty.className = "chat-list-empty";
    empty.textContent = q ? "No matching chats." : "Your conversations appear here.";
    frag.append(empty);
    els.chatList.replaceChildren(frag);
    return;
  }

  let lastGroup = "";
  for (const chat of filtered) {
    const group = dateGroupLabel(chat.updatedAt);
    if (group !== lastGroup) {
      const label = document.createElement("div");
      label.className = "chat-group-label";
      label.textContent = group;
      frag.append(label);
      lastGroup = group;
    }

    const row = document.createElement("div");
    row.className = chat.id === state.activeChatId ? "chat-item active" : "chat-item";

    const selectBtn = document.createElement("button");
    selectBtn.type = "button";
    selectBtn.className = "chat-item-select";
    selectBtn.textContent = chat.title || "New chat";
    selectBtn.title = chat.title || "New chat";
    selectBtn.addEventListener("click", () => {
      if (state.isGenerating) stopGeneration();
      state.activeChatId = chat.id;
      state.editingMsgId = null;
      state.autoFollow = true;
      renderAll();
      closeMobileSidebar();
      scrollToBottom(true);
    });

    const actions = document.createElement("div");
    actions.className = "chat-item-actions";

    const deleteBtn = document.createElement("button");
    deleteBtn.type = "button";
    deleteBtn.className = "chat-item-btn delete";
    deleteBtn.setAttribute("aria-label", `Delete ${chat.title}`);
    deleteBtn.title = "Delete chat";
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("width", "14");
    svg.setAttribute("height", "14");
    svg.setAttribute("fill", "none");
    svg.setAttribute("stroke", "currentColor");
    svg.setAttribute("stroke-width", "1.9");
    svg.setAttribute("stroke-linecap", "round");
    svg.setAttribute("stroke-linejoin", "round");
    const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
    path.setAttribute("d", "M4 7h16M10 11v6m4-6v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2");
    svg.append(path);
    deleteBtn.append(svg);

    deleteBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      confirmDeleteChat(chat.id);
    });

    actions.append(deleteBtn);
    row.append(selectBtn, actions);
    frag.append(row);
  }

  els.chatList.replaceChildren(frag);
}

function confirmDeleteChat(chatId) {
  const chat = state.conversations.find((c) => c.id === chatId);
  if (!chat) return;

  els.confirmTitle.textContent = "Delete conversation?";
  els.confirmBody.textContent = `"${chat.title}" will be removed from this browser.`;

  const onClose = () => {
    els.confirmDialog.removeEventListener("close", onClose);
    if (els.confirmDialog.returnValue === "confirm") {
      if (state.activeChatId === chatId && state.isGenerating) stopGeneration();
      state.conversations = state.conversations.filter((c) => c.id !== chatId);
      if (state.activeChatId === chatId) {
        state.activeChatId = state.conversations[0]?.id || null;
      }
      persistChats();
      renderAll();
      showToast("Conversation deleted");
    }
  };

  els.confirmDialog.addEventListener("close", onClose);
  if (typeof els.confirmDialog.showModal === "function") {
    els.confirmDialog.showModal();
  } else if (window.confirm(`Delete "${chat.title}"?`)) {
    state.conversations = state.conversations.filter((c) => c.id !== chatId);
    if (state.activeChatId === chatId) state.activeChatId = state.conversations[0]?.id || null;
    persistChats();
    renderAll();
  }
}

function createMelmaAvatar(isStreaming) {
  const wrap = document.createElement("div");
  wrap.className = isStreaming ? "assistant-avatar is-streaming" : "assistant-avatar";
  wrap.setAttribute("aria-hidden", "true");

  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 32 32");
  svg.setAttribute("width", "17");
  svg.setAttribute("height", "17");
  svg.setAttribute("fill", "none");

  const p1 = document.createElementNS("http://www.w3.org/2000/svg", "path");
  p1.setAttribute("d", "M5 23V13C5 9.962 7.462 7.5 10.5 7.5C13.538 7.5 16 9.962 16 13V23");
  p1.setAttribute("stroke", "currentColor");
  p1.setAttribute("stroke-width", "2.9");
  p1.setAttribute("stroke-linecap", "round");

  const p2 = document.createElementNS("http://www.w3.org/2000/svg", "path");
  p2.setAttribute("d", "M16 23V13C16 9.962 18.462 7.5 21.5 7.5C24.538 7.5 27 9.962 27 13V23");
  p2.setAttribute("stroke", "currentColor");
  p2.setAttribute("stroke-width", "2.9");
  p2.setAttribute("stroke-linecap", "round");

  const c = document.createElementNS("http://www.w3.org/2000/svg", "circle");
  c.setAttribute("cx", "16");
  c.setAttribute("cy", "23");
  c.setAttribute("r", "2.3");
  c.setAttribute("fill", "var(--accent)");

  svg.append(p1, p2, c);
  wrap.append(svg);
  return wrap;
}

function buildMessageElement(msg, isLastAssistant) {
  const article = document.createElement("article");
  article.className = `message message-${msg.role}`;
  article.dataset.msgId = msg.id;

  if (msg.role === "user") {
    if (state.editingMsgId === msg.id) {
      const box = document.createElement("div");
      box.className = "edit-box";
      const ta = document.createElement("textarea");
      ta.value = msg.content;
      ta.setAttribute("aria-label", "Edit message");

      const btns = document.createElement("div");
      btns.className = "edit-box-actions";

      const cancelBtn = document.createElement("button");
      cancelBtn.type = "button";
      cancelBtn.className = "dialog-btn dialog-btn-secondary";
      cancelBtn.textContent = "Cancel";
      cancelBtn.addEventListener("click", () => {
        state.editingMsgId = null;
        renderMessages();
      });

      const resendBtn = document.createElement("button");
      resendBtn.type = "button";
      resendBtn.className = "stop-btn";
      resendBtn.textContent = "Save and resend";
      resendBtn.addEventListener("click", () => {
        const nextText = ta.value.trim();
        if (!nextText) return;
        state.editingMsgId = null;
        editAndResend(msg.id, nextText);
      });

      btns.append(cancelBtn, resendBtn);
      box.append(ta, btns);
      article.append(box);
      queueMicrotask(() => ta.focus());
      return article;
    }

    const bubble = document.createElement("div");
    bubble.className = "user-bubble";
    bubble.textContent = msg.content;
    article.append(bubble);

    const actions = document.createElement("div");
    actions.className = "user-actions";

    const copyBtn = document.createElement("button");
    copyBtn.type = "button";
    copyBtn.className = "msg-action-btn";
    copyBtn.textContent = "Copy";
    copyBtn.addEventListener("click", () => copyText(msg.content, copyBtn));

    const editBtn = document.createElement("button");
    editBtn.type = "button";
    editBtn.className = "msg-action-btn";
    editBtn.textContent = "Edit";
    editBtn.disabled = state.isGenerating;
    editBtn.addEventListener("click", () => {
      state.editingMsgId = msg.id;
      renderMessages();
    });

    actions.append(copyBtn, editBtn);
    article.append(actions);
    return article;
  }

  // Assistant message
  const isStreamingThis = state.isGenerating && state.streamingMsgId === msg.id;
  const row = document.createElement("div");
  row.className = "assistant-row";
  row.append(createMelmaAvatar(isStreamingThis));

  const col = document.createElement("div");
  col.className = "assistant-content-col";

  const head = document.createElement("div");
  head.className = "assistant-name";
  head.append(document.createTextNode("Melma"));
  if (isStreamingThis && state.activeStatusText) {
    const st = document.createElement("span");
    st.className = "stream-status";
    st.textContent = state.activeStatusText;
    head.append(st);
  }
  col.append(head);

  if (msg.reasoning) {
    const details = document.createElement("details");
    details.className = "reasoning-box";
    if (isStreamingThis && !msg.content) details.open = true;
    const summary = document.createElement("summary");
    summary.textContent = isStreamingThis && !msg.content ? "Thinking" : "Thought process";
    const body = document.createElement("div");
    body.className = "reasoning-text";
    body.textContent = msg.reasoning;
    details.append(summary, body);
    col.append(details);
  }

  if (msg.content) {
    const md = document.createElement("div");
    md.className = "markdown-body";
    renderMarkdown(md, msg.content, { streaming: isStreamingThis });
    col.append(md);
  } else if (isStreamingThis && !msg.error) {
    const dots = document.createElement("div");
    dots.className = "thinking-dots";
    dots.setAttribute("aria-label", "Generating response");
    dots.append(document.createElement("span"), document.createElement("span"), document.createElement("span"));
    col.append(dots);
  }

  if (msg.error) {
    const card = document.createElement("div");
    card.className = "error-card";

    const title = document.createElement("div");
    title.className = "error-title";
    title.textContent = msg.error.message || "Could not get a response.";
    card.append(title);

    if (Array.isArray(msg.error.attempts) && msg.error.attempts.length > 0) {
      const ul = document.createElement("ul");
      ul.className = "error-attempts";
      for (const a of msg.error.attempts) {
        const li = document.createElement("li");
        li.textContent = `${a.name}: ${a.reason || a.status}`;
        ul.append(li);
      }
      card.append(ul);
    }

    const retryBtn = document.createElement("button");
    retryBtn.type = "button";
    retryBtn.className = "error-retry-btn";
    retryBtn.textContent = "Try again";
    retryBtn.addEventListener("click", () => regenerateLastResponse());
    card.append(retryBtn);

    col.append(card);
  }

  if (!isStreamingThis && (msg.content || msg.meta)) {
    const footer = document.createElement("div");
    footer.className = "msg-footer";

    if (msg.content) {
      const copyBtn = document.createElement("button");
      copyBtn.type = "button";
      copyBtn.className = "msg-action-btn";
      copyBtn.textContent = "Copy";
      copyBtn.addEventListener("click", () => copyText(msg.content, copyBtn));
      footer.append(copyBtn);
    }

    if (isLastAssistant) {
      const retryBtn = document.createElement("button");
      retryBtn.type = "button";
      retryBtn.className = "msg-action-btn";
      retryBtn.textContent = "Retry";
      retryBtn.disabled = state.isGenerating;
      retryBtn.addEventListener("click", () => regenerateLastResponse());
      footer.append(retryBtn);
    }

    if (msg.meta?.providerName) {
      const prov = document.createElement("span");
      prov.className = "provider-meta";

      const dot = document.createElement("span");
      dot.className = "status-dot";
      dot.dataset.provider = msg.meta.provider;

      const label = document.createElement("span");
      label.textContent = msg.meta.model
        ? `${msg.meta.providerName} (${msg.meta.model})`
        : msg.meta.providerName;
      prov.append(dot, label);
      footer.append(prov);

      if (Array.isArray(msg.meta.switchedFrom) && msg.meta.switchedFrom.length > 0) {
        const sw = document.createElement("span");
        sw.className = "switched-note";
        sw.textContent = `Switched from ${msg.meta.switchedFrom.join(", ")}`;
        const detailsTitle = (msg.meta.attempts || [])
          .filter((a) => a.status === "failed")
          .map((a) => `${a.name}: ${a.reason}`)
          .join("\n");
        if (detailsTitle) sw.title = detailsTitle;
        footer.append(sw);
      }
    }

    col.append(footer);
  }

  row.append(col);
  article.append(row);
  return article;
}

function renderMessages() {
  const chat = getActiveChat();
  const hasMessages = Boolean(chat && chat.messages.length > 0);
  els.emptyState.hidden = hasMessages;
  els.messages.hidden = !hasMessages;
  els.chatTitle.textContent = chat ? chat.title : "Melma";
  els.exportChatBtn.disabled = !hasMessages;

  if (!hasMessages) {
    els.messages.replaceChildren();
    return;
  }

  let lastAssistantId = null;
  for (let i = chat.messages.length - 1; i >= 0; i--) {
    if (chat.messages[i].role === "assistant") {
      lastAssistantId = chat.messages[i].id;
      break;
    }
  }

  const frag = document.createDocumentFragment();
  for (const msg of chat.messages) {
    frag.append(buildMessageElement(msg, msg.id === lastAssistantId));
  }
  els.messages.replaceChildren(frag);
}

function scheduleRenderMessages() {
  if (state.renderRaf) return;
  state.renderRaf = requestAnimationFrame(() => {
    state.renderRaf = null;
    renderMessages();
    if (state.autoFollow) scrollToBottom(false);
  });
}

function renderAll() {
  renderSidebar();
  renderMessages();
  updateComposerState();
}

function scrollToBottom(force) {
  if (!force && !state.autoFollow) return;
  els.chatViewport.scrollTop = els.chatViewport.scrollHeight;
  els.scrollBottomBtn.hidden = true;
}

async function copyText(text, btn) {
  try {
    await navigator.clipboard.writeText(text);
    const prev = btn.textContent;
    btn.textContent = "Copied";
    setTimeout(() => {
      btn.textContent = prev;
    }, 1400);
  } catch {
    showToast("Copy failed in this browser.");
  }
}

function deriveChatTitle(text) {
  const clean = text.replace(/\s+/g, " ").trim();
  return clean.length > 42 ? `${clean.slice(0, 42).trim()}...` : clean || "New chat";
}

function ensureActiveChat(firstMessageText) {
  let chat = getActiveChat();
  if (!chat) {
    chat = {
      id: createId("chat"),
      title: deriveChatTitle(firstMessageText),
      createdAt: Date.now(),
      updatedAt: Date.now(),
      messages: [],
    };
    state.conversations.unshift(chat);
    state.activeChatId = chat.id;
  } else if (chat.messages.length === 0) {
    chat.title = deriveChatTitle(firstMessageText);
  }
  return chat;
}

function startNewChat() {
  if (state.isGenerating) stopGeneration();
  state.activeChatId = null;
  state.editingMsgId = null;
  state.autoFollow = true;
  renderAll();
  closeMobileSidebar();
  els.messageInput.focus();
}

function stopGeneration() {
  if (state.abortController) {
    state.abortController.abort();
    state.abortController = null;
  }
  state.isGenerating = false;
  state.streamingMsgId = null;
  state.activeStatusText = "";
  persistChats();
  renderMessages();
  updateComposerState();
}

async function streamAssistantReply(chat) {
  const assistantMsg = {
    id: createId("msg"),
    role: "assistant",
    content: "",
    reasoning: "",
    meta: null,
    error: null,
    createdAt: Date.now(),
  };
  chat.messages.push(assistantMsg);
  chat.updatedAt = Date.now();

  const historyPayload = chat.messages
    .slice(0, -1)
    .filter((m) => (m.role === "user" || m.role === "assistant") && m.content)
    .map((m) => ({ role: m.role, content: m.content }));

  const controller = new AbortController();
  state.abortController = controller;
  state.isGenerating = true;
  state.streamingMsgId = assistantMsg.id;
  state.activeStatusText = "Connecting";
  state.autoFollow = true;

  renderAll();
  scrollToBottom(true);

  try {
    const response = await fetch("/api/chat", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        messages: historyPayload,
        route: state.prefs.route,
        freeaiModel: state.prefs.freeaiModel,
      }),
      signal: controller.signal,
    });

    if (!response.ok) {
      const errData = await response.json().catch(() => ({}));
      throw new Error(errData.error || `Request failed (HTTP ${response.status})`);
    }

    if (!response.body) {
      throw new Error("Server returned an empty stream.");
    }

    const reader = response.body.getReader();
    const decoder = new TextDecoder("utf-8");
    let buffer = "";

    const handleSseBlock = (block) => {
      let eventName = "message";
      const dataLines = [];
      for (const rawLine of block.split("\n")) {
        const line = rawLine.trimEnd();
        if (!line || line.startsWith(":")) continue;
        if (line.startsWith("event:")) {
          eventName = line.slice(6).trim();
        } else if (line.startsWith("data:")) {
          dataLines.push(line.slice(5).trimStart());
        }
      }
      if (dataLines.length === 0) return;

      let data;
      try {
        data = JSON.parse(dataLines.join("\n"));
      } catch {
        return;
      }

      if (eventName === "status") {
        if (data.state === "fallback") {
          state.activeStatusText = `Switching to ${data.providerName}`;
        } else {
          state.activeStatusText = `Connecting to ${data.providerName}`;
        }
        els.sidebarStatusDot.dataset.provider = data.provider;
        scheduleRenderMessages();
      } else if (eventName === "meta") {
        assistantMsg.meta = data;
        state.activeStatusText = `Answering via ${data.providerName}`;
        els.sidebarStatusDot.dataset.provider = data.provider;
        scheduleRenderMessages();
      } else if (eventName === "reasoning") {
        assistantMsg.reasoning += data.delta || "";
        scheduleRenderMessages();
      } else if (eventName === "token") {
        assistantMsg.content += data.delta || "";
        state.activeStatusText = "";
        scheduleRenderMessages();
      } else if (eventName === "reset") {
        assistantMsg.reasoning = "";
        assistantMsg.content = "";
        assistantMsg.meta = null;
        state.activeStatusText = `${data.failedProvider} failed, switching`;
        scheduleRenderMessages();
      } else if (eventName === "done") {
        assistantMsg.meta = data;
        state.activeStatusText = "";
      } else if (eventName === "error") {
        assistantMsg.error = {
          message: data.message || "All providers failed to respond.",
          attempts: data.attempts || [],
        };
        els.sidebarStatusDot.dataset.provider = "error";
        state.activeStatusText = "";
      }
    };

    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      buffer += decoder.decode(value, { stream: true });
      buffer = buffer.replace(/\r\n/g, "\n");
      let idx;
      while ((idx = buffer.indexOf("\n\n")) !== -1) {
        const block = buffer.slice(0, idx);
        buffer = buffer.slice(idx + 2);
        handleSseBlock(block);
      }
    }

    if (buffer.trim()) {
      handleSseBlock(buffer);
    }

    if (!assistantMsg.content && !assistantMsg.error) {
      assistantMsg.error = {
        message: "The provider returned an empty answer.",
        attempts: [],
      };
    }
  } catch (err) {
    if (err?.name === "AbortError") {
      if (!assistantMsg.content && !assistantMsg.reasoning) {
        chat.messages = chat.messages.filter((m) => m.id !== assistantMsg.id);
      }
    } else {
      assistantMsg.error = {
        message: err?.message || "Connection interrupted.",
        attempts: [],
      };
    }
  } finally {
    if (state.abortController === controller) {
      state.abortController = null;
      state.isGenerating = false;
      state.streamingMsgId = null;
      state.activeStatusText = "";
    }
    if (state.renderRaf) {
      cancelAnimationFrame(state.renderRaf);
      state.renderRaf = null;
    }
    chat.updatedAt = Date.now();
    persistChats();
    renderAll();
    if (state.autoFollow) scrollToBottom(false);
    els.messageInput.focus();
  }
}

function sendPrompt(rawText) {
  const text = String(rawText || "").trim();
  if (!text || state.isGenerating) return;

  const chat = ensureActiveChat(text);
  chat.messages.push({
    id: createId("msg"),
    role: "user",
    content: text,
    createdAt: Date.now(),
  });
  chat.updatedAt = Date.now();
  persistChats();

  els.messageInput.value = "";
  updateComposerState();
  streamAssistantReply(chat);
}

function editAndResend(msgId, newText) {
  const chat = getActiveChat();
  if (!chat || state.isGenerating) return;
  const idx = chat.messages.findIndex((m) => m.id === msgId);
  if (idx === -1) return;
  chat.messages = chat.messages.slice(0, idx);
  chat.messages.push({
    id: createId("msg"),
    role: "user",
    content: newText,
    createdAt: Date.now(),
  });
  chat.updatedAt = Date.now();
  persistChats();
  streamAssistantReply(chat);
}

function regenerateLastResponse() {
  const chat = getActiveChat();
  if (!chat || state.isGenerating) return;
  while (chat.messages.length > 0 && chat.messages[chat.messages.length - 1].role === "assistant") {
    chat.messages.pop();
  }
  if (chat.messages.length === 0) return;
  persistChats();
  streamAssistantReply(chat);
}

function exportActiveChat() {
  const chat = getActiveChat();
  if (!chat || chat.messages.length === 0) return;
  const lines = [`# ${chat.title}`, ""];
  for (const m of chat.messages) {
    const who = m.role === "user" ? "You" : "Melma";
    const meta = m.meta?.providerName ? ` (${m.meta.providerName}: ${m.meta.model || ""})` : "";
    lines.push(`## ${who}${meta}`, "", m.content || "", "");
  }
  const blob = new Blob([lines.join("\n")], { type: "text/markdown;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = `${chat.title.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "melma-chat"}.md`;
  document.body.append(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
  showToast("Exported chat as Markdown");
}

async function loadServerConfig() {
  try {
    const res = await fetch("/api/config");
    if (!res.ok) return;
    const data = await res.json();
    if (Array.isArray(data.providers) && data.providers.length > 0) {
      state.providers = data.providers;
      updateRouteUI();
    }
  } catch {
    // Keep client defaults until server replies.
  }
}

function bindEvents() {
  els.composerForm.addEventListener("submit", (e) => {
    e.preventDefault();
    sendPrompt(els.messageInput.value);
  });

  els.messageInput.addEventListener("input", updateComposerState);

  els.messageInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      sendPrompt(els.messageInput.value);
    }
  });

  els.stopBtn.addEventListener("click", stopGeneration);
  els.newChatBtn.addEventListener("click", startNewChat);
  els.brandHome.addEventListener("click", (e) => {
    e.preventDefault();
    startNewChat();
  });

  els.searchInput.addEventListener("input", (e) => {
    state.searchQuery = e.target.value;
    renderSidebar();
  });

  els.starterGrid.addEventListener("click", (e) => {
    const chip = e.target.closest(".starter-chip");
    if (!chip) return;
    sendPrompt(chip.dataset.prompt || "");
  });

  els.sidebarToggleBtn.addEventListener("click", () => {
    if (window.innerWidth <= MOBILE_BREAKPOINT) {
      const opening = !els.appShell.classList.contains("mobile-sidebar-open");
      els.appShell.classList.toggle("mobile-sidebar-open", opening);
      els.sidebarBackdrop.hidden = !opening;
      els.sidebarToggleBtn.setAttribute("aria-expanded", String(opening));
    } else {
      state.prefs.sidebarCollapsed = !state.prefs.sidebarCollapsed;
      persistPrefs();
      applySidebarState();
    }
  });

  els.sidebarCloseBtn.addEventListener("click", closeMobileSidebar);
  els.sidebarBackdrop.addEventListener("click", closeMobileSidebar);

  els.themeToggleBtn.addEventListener("click", () => {
    state.prefs.theme = state.prefs.theme === "dark" ? "light" : "dark";
    persistPrefs();
    applyTheme();
  });

  els.routeTrigger.addEventListener("click", () => toggleRoutePanel());
  els.sidebarStatusBtn.addEventListener("click", () => {
    closeMobileSidebar();
    toggleRoutePanel(true);
  });

  els.freeaiModelSelect.addEventListener("change", (e) => {
    state.prefs.freeaiModel = e.target.value;
    persistPrefs();
    updateRouteUI();
  });

  els.healthCheckBtn.addEventListener("click", runHealthCheck);
  els.exportChatBtn.addEventListener("click", exportActiveChat);

  els.scrollBottomBtn.addEventListener("click", () => {
    state.autoFollow = true;
    scrollToBottom(true);
  });

  els.chatViewport.addEventListener("scroll", () => {
    const el = els.chatViewport;
    els.topbar.classList.toggle("scrolled", el.scrollTop > 8);
    const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    const nearBottom = distanceFromBottom < 120;
    state.autoFollow = nearBottom;
    els.scrollBottomBtn.hidden = nearBottom || el.scrollHeight <= el.clientHeight + 80;
  });

  document.addEventListener("click", (e) => {
    if (els.routePanel.hidden) return;
    if (
      els.routePanel.contains(e.target) ||
      els.routeTrigger.contains(e.target) ||
      els.sidebarStatusBtn.contains(e.target)
    ) {
      return;
    }
    toggleRoutePanel(false);
  });

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      if (!els.routePanel.hidden) toggleRoutePanel(false);
      closeMobileSidebar();
    }
  });

  els.confirmDialog.addEventListener("click", (e) => {
    if (e.target === els.confirmDialog) {
      els.confirmDialog.close("cancel");
    }
  });

  window.addEventListener("resize", applySidebarState);
}

applyTheme();
applySidebarState();
updateRouteUI();
renderAll();
bindEvents();
loadServerConfig();
