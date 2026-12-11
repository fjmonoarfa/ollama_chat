/** Application bootstrap and event orchestration for Gemini-style Ollama Chat (Rust). */

import {
  adminListUsers,
  clearAllConversations,
  deleteConversation,
  fetchAuthMe,
  fetchConversationDetail,
  fetchConversations,
  fetchDbConnections,
  fetchHealth,
  fetchModels,
  fetchNotebookSources,
  fetchSettings,
  resetSettings,
  saveSettings,
  updateConversation,
} from "./api.js";
import { initAuthUi } from "./auth_modal.js";
import { initChatView } from "./chat_view.js";
import { initComposer } from "./composer.js";
import { initModelSelector } from "./model_selector.js";
import { initNotebookPanel } from "./notebook_panel.js";
import { initSettingsModal } from "./settings_modal.js";
import { initSidebar } from "./sidebar.js";
import { getState, IDLE_STREAM, setState, subscribe } from "./state.js";
import { createStreamController } from "./stream_controller.js";
import { buildActivePath, indexMessageTree, resolveLeaf } from "./tree.js";
import { showToast } from "./ui_helpers.js";

const THEME_STORAGE_KEY = "ollama_gemini_theme";
const MAX_EPHEMERAL_TURNS = 60;
const MAX_EPHEMERAL_CHARS = 60000;

async function bootstrap() {
  const themeToggleBtn = document.getElementById("theme-toggle-btn");
  const tempChatBtn = document.getElementById("temp-chat-btn");
  const tempBanner = document.getElementById("temp-mode-banner");
  const exitTempBtn = document.getElementById("exit-temp-mode-btn");

  let openConvSeq = 0;
  let searchSeq = 0;

  const authUi = initAuthUi({
    onAuthenticated: () => loadWorkspaceData(),
    onLoggedOut: handleLoggedOut,
    onOpenAccountTab: () => settingsModal.open("account"),
  });

  const sidebar = initSidebar({
    onNewChat: startNewChat,
    onSelectConversation: openConversation,
    onSearch: refreshConversations,
    onTogglePin: async (conv) => {
      try {
        await updateConversation(conv.id, { pinned: !conv.pinned });
        await refreshConversations(getState().searchQuery);
      } catch (err) {
        showToast(err.message, "error");
      }
    },
    onRename: async (convId, title) => {
      try {
        await updateConversation(convId, { title });
        await refreshConversations(getState().searchQuery);
        showToast("Judul obrolan diperbarui.", "success");
      } catch (err) {
        showToast(err.message, "error");
      }
    },
    onDelete: async (convId) => {
      try {
        await deleteConversation(convId);
        if (getState().activeConversationId === convId) {
          startNewChat();
        }
        await refreshConversations(getState().searchQuery);
        showToast("Obrolan dihapus.", "success");
      } catch (err) {
        showToast(err.message, "error");
      }
    },
    onOpenSettings: () => settingsModal.open("model"),
  });

  const modelSelector = initModelSelector({
    onSelectModel: (modelName) => {
      setState({ selectedModel: modelName });
      const activeId = getState().activeConversationId;
      if (activeId && !getState().temporaryMode) {
        updateConversation(activeId, { model: modelName }).catch(() => {});
      }
    },
    onRefreshModels: () => refreshModels(true),
  });

  const chatView = initChatView({
    onSuggestionClick: (prompt) => handleSendPrompt(prompt, []),
    onStartEdit: (msgId) => {
      if (!getState().stream.active) {
        setState({ editingMessageId: msgId });
      }
    },
    onCancelEdit: () => setState({ editingMessageId: null }),
    onSubmitEdit: handleEditMessage,
    onRegenerate: handleRegenerateMessage,
    onSwitchBranch: handleSwitchBranch,
  });

  const streamCtrl = createStreamController({
    chatView,
    onConversationsChanged: () => refreshConversations(getState().searchQuery),
    onHealthChanged: refreshHealth,
  });

  const composer = initComposer({
    onSend: handleSendPrompt,
    onStop: () => streamCtrl.stopActiveStream(),
    onToggleThink: () => setState((prev) => ({ thinkEnabled: !prev.thinkEnabled })),
    onToggleTool: (toolKey) => {
      setState((prev) => {
        const nextVal = !prev.tools[toolKey];
        if (toolKey === "notebook" && nextVal && prev.notebookSources.filter((s) => s.enabled).length === 0) {
          notebookPanel.open();
          showToast("Unggah atau centang dokumen di panel Notebook.", "info");
        }
        if (toolKey === "database" && nextVal && prev.dbConnections.filter((c) => c.enabled).length === 0) {
          settingsModal.open("database");
          showToast("Tambahkan koneksi MySQL atau PostgreSQL terlebih dahulu.", "info");
        }
        return { tools: Object.freeze({ ...prev.tools, [toolKey]: nextVal }) };
      });
    },
  });

  const notebookPanel = initNotebookPanel({
    onSourcesChanged: async (autoEnableTool) => {
      await refreshNotebookSources();
      if (autoEnableTool && !getState().tools.notebook) {
        setState((prev) => ({ tools: Object.freeze({ ...prev.tools, notebook: true }) }));
      }
    },
  });

  const settingsModal = initSettingsModal({
    onTestConnection: refreshHealth,
    onRefreshDbConnections: refreshDbConnections,
    onRefreshAdminUsers: refreshAdminUsers,
    onSaveSettings: async (patch) => {
      try {
        const res = await saveSettings(patch);
        setState({
          settings: res.settings,
          selectedModel: res.settings.default_model || getState().selectedModel,
          thinkEnabled: Boolean(res.settings.think_default),
        });
        showToast("Pengaturan berhasil disimpan.", "success");
        return true;
      } catch (err) {
        showToast(err.message, "error");
        return false;
      }
    },
    onResetSettings: async () => {
      try {
        const res = await resetSettings();
        setState({
          settings: res.settings,
          selectedModel: res.settings.default_model || getState().selectedModel,
          thinkEnabled: Boolean(res.settings.think_default),
        });
        showToast("Pengaturan dikembalikan ke bawaan.", "success");
      } catch (err) {
        showToast(err.message, "error");
      }
    },
    onClearAllHistory: async () => {
      try {
        await clearAllConversations();
        startNewChat();
        await refreshConversations("");
        showToast("Semua riwayat obrolan telah dihapus.", "success");
        return true;
      } catch (err) {
        showToast(err.message, "error");
        return false;
      }
    },
  });

  subscribe((state, prev) => {
    if (state.authLoaded !== prev.authLoaded || state.user !== prev.user || state.oidc !== prev.oidc) {
      authUi.render();
    }
    if (
      state.conversations !== prev.conversations ||
      state.activeConversationId !== prev.activeConversationId ||
      state.temporaryMode !== prev.temporaryMode
    ) {
      sidebar.render();
    }
    if (state.health !== prev.health) {
      sidebar.renderHealth(state.health);
      settingsModal.renderHealthDetails(state.health);
    }
    if (state.models !== prev.models || state.selectedModel !== prev.selectedModel) {
      modelSelector.render();
      composer.syncControls();
    }
    if (state.notebookSources !== prev.notebookSources) {
      notebookPanel.render();
    }
    if (state.dbConnections !== prev.dbConnections) {
      settingsModal.renderDbConnections();
    }
    if (state.adminUsers !== prev.adminUsers) {
      settingsModal.renderAdminUsers();
    }
    if (state.pendingAttachments !== prev.pendingAttachments) {
      composer.renderAttachments();
    }
    if (state.thinkEnabled !== prev.thinkEnabled || state.tools !== prev.tools || state.stream !== prev.stream) {
      composer.syncControls();
    }
    if (state.temporaryMode !== prev.temporaryMode) {
      tempChatBtn.classList.toggle("is-active", state.temporaryMode);
      tempChatBtn.setAttribute("aria-pressed", String(state.temporaryMode));
      tempBanner.hidden = !state.temporaryMode;
    }
    if (
      state.activeLeafId !== prev.activeLeafId ||
      state.editingMessageId !== prev.editingMessageId ||
      state.childrenByParent !== prev.childrenByParent
    ) {
      chatView.renderFull();
    }
  });

  themeToggleBtn.addEventListener("click", () => {
    const next = getState().theme === "dark" ? "light" : "dark";
    document.documentElement.setAttribute("data-theme", next);
    try {
      localStorage.setItem(THEME_STORAGE_KEY, next);
    } catch (_err) {
      // Ignore storage error
    }
    setState({ theme: next });
  });

  function setTemporaryMode(enabled) {
    if (getState().stream.active) {
      streamCtrl.stopActiveStream();
    }
    openConvSeq++;
    setState({
      temporaryMode: enabled,
      activeConversationId: null,
      messagesById: {},
      childrenByParent: {},
      activeLeafId: null,
      editingMessageId: null,
      stream: IDLE_STREAM,
    });
    composer.focus();
  }

  tempChatBtn.addEventListener("click", () => setTemporaryMode(!getState().temporaryMode));
  exitTempBtn.addEventListener("click", () => setTemporaryMode(false));

  document.addEventListener("keydown", (ev) => {
    if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === "k") {
      ev.preventDefault();
      sidebar.focusSearch();
    } else if ((ev.ctrlKey || ev.metaKey) && ev.shiftKey && ev.key.toLowerCase() === "o") {
      ev.preventDefault();
      startNewChat();
    }
  });

  function startNewChat() {
    if (getState().stream.active) {
      streamCtrl.stopActiveStream();
    }
    openConvSeq++;
    setState({
      activeConversationId: null,
      temporaryMode: false,
      messagesById: {},
      childrenByParent: {},
      activeLeafId: null,
      editingMessageId: null,
      stream: IDLE_STREAM,
    });
    composer.focus();
  }

  function handleLoggedOut() {
    if (getState().stream.active) {
      streamCtrl.stopActiveStream();
    }
    setState({
      user: null,
      authLoaded: true,
      conversations: [],
      notebookSources: [],
      dbConnections: [],
      adminUsers: [],
      activeConversationId: null,
      messagesById: {},
      childrenByParent: {},
      activeLeafId: null,
      stream: IDLE_STREAM,
    });
  }

  async function refreshHealth() {
    try {
      setState({ health: await fetchHealth() });
    } catch (_err) {
      setState({ health: { connected: false, error: "Gagal menghubungi API health." } });
    }
  }

  async function refreshModels(forceRefresh = false) {
    try {
      const data = await fetchModels(forceRefresh);
      const models = data.models || [];
      const current = getState().selectedModel;
      const preferred = models.some((m) => m.name === current)
        ? current
        : models.find((m) => m.name === data.default_model)?.name || models[0]?.name || current;
      setState({ models, selectedModel: preferred });
      if (forceRefresh) {
        showToast(`${models.length} model Ollama dimuat.`, "success");
      }
    } catch (err) {
      showToast(err.message || "Gagal memuat daftar model Ollama.", "error");
    }
  }

  async function refreshConversations(query = "") {
    const seq = ++searchSeq;
    try {
      const data = await fetchConversations(query);
      if (seq === searchSeq) {
        setState({ conversations: data.conversations || [], searchQuery: query });
      }
    } catch (err) {
      if (seq === searchSeq && err?.status !== 401) {
        showToast(err.message || "Gagal memuat riwayat.", "error");
      }
    }
  }

  async function refreshNotebookSources() {
    try {
      const data = await fetchNotebookSources();
      setState({ notebookSources: data.sources || [] });
    } catch (_err) {
      // Ignore if unauthenticated
    }
  }

  async function refreshDbConnections() {
    try {
      const data = await fetchDbConnections();
      setState({ dbConnections: data.connections || [] });
    } catch (_err) {
      // Ignore if unauthenticated
    }
  }

  async function refreshAdminUsers() {
    if (getState().user?.role !== "admin") {
      return;
    }
    try {
      const data = await adminListUsers();
      setState({ adminUsers: data.users || [] });
    } catch (_err) {
      // Ignore
    }
  }

  async function openConversation(conversationId) {
    if (getState().stream.active) {
      await streamCtrl.stopActiveStream();
    }
    const seq = ++openConvSeq;
    try {
      const data = await fetchConversationDetail(conversationId);
      if (seq !== openConvSeq) {
        return;
      }
      const { messagesById, childrenByParent } = indexMessageTree(data.messages || []);
      setState({
        temporaryMode: false,
        activeConversationId: data.conversation.id,
        selectedModel: data.conversation.model || getState().selectedModel,
        messagesById,
        childrenByParent,
        activeLeafId: data.conversation.active_leaf_id,
        editingMessageId: null,
        stream: IDLE_STREAM,
      });
      chatView.scrollToBottom(true);
    } catch (err) {
      if (seq === openConvSeq) {
        showToast(err.message || "Gagal membuka obrolan.", "error");
      }
    }
  }

  function handleSwitchBranch(targetMessageId) {
    const state = getState();
    if (state.stream.active) {
      return;
    }
    const leafId = resolveLeaf(state.messagesById, state.childrenByParent, targetMessageId);
    setState({ activeLeafId: leafId, editingMessageId: null });
    if (state.activeConversationId && !state.temporaryMode && leafId) {
      updateConversation(state.activeConversationId, { active_leaf_id: leafId }).catch(() => {});
    }
  }

  async function handleSendPrompt(content, attachments) {
    const state = getState();
    if (state.stream.active || !state.user) {
      return;
    }
    const parentId = state.activeLeafId;
    const tempUserId = `pending-u-${Date.now()}`;
    const tempAsstId = `pending-a-${Date.now()}`;

    const payload = {
      conversation_id: state.temporaryMode ? null : state.activeConversationId,
      parent_id: state.temporaryMode ? null : parentId,
      model: state.selectedModel,
      content,
      think: state.thinkEnabled,
      temporary: state.temporaryMode,
      tools: { ...state.tools },
      attachments: (attachments || []).map((att) => ({
        name: att.name,
        kind: att.kind,
        mime_type: att.mime_type,
        text_content: att.kind === "text" ? att.text_content : null,
        data_base64: att.kind === "image" ? att.data_base64 : null,
      })),
    };

    if (state.temporaryMode) {
      const priorPath = buildActivePath(state.messagesById, state.childrenByParent, state.activeLeafId);
      payload.ephemeral_history = priorPath
        .filter((m) => m.content && m.content.trim())
        .slice(-MAX_EPHEMERAL_TURNS)
        .map((m) => ({ role: m.role, content: m.content.slice(0, MAX_EPHEMERAL_CHARS) }));
    }

    await streamCtrl.runSseFlow({
      url: "/api/chat/stream",
      payload,
      optimisticUser: {
        id: tempUserId,
        parent_id: parentId,
        role: "user",
        content,
        model: state.selectedModel,
        status: "completed",
        attachments: attachments || [],
      },
      optimisticAssistant: {
        id: tempAsstId,
        parent_id: tempUserId,
        role: "assistant",
        content: "",
        thinking: "",
        thinking_duration_ms: 0,
        tool_events: [],
        model: state.selectedModel,
        status: "streaming",
        attachments: [],
      },
    });
  }

  async function handleEditMessage(messageId, newContent) {
    const state = getState();
    if (state.stream.active) {
      return;
    }
    const original = state.messagesById[messageId];
    if (!original) {
      return;
    }
    const tempUserId = `pending-edit-u-${Date.now()}`;
    const tempAsstId = `pending-edit-a-${Date.now()}`;

    await streamCtrl.runSseFlow({
      url: `/api/messages/${encodeURIComponent(messageId)}/edit`,
      payload: {
        content: newContent,
        model: state.selectedModel,
        think: state.thinkEnabled,
        tools: { ...state.tools },
      },
      optimisticUser: {
        id: tempUserId,
        parent_id: original.parent_id,
        role: "user",
        content: newContent,
        model: state.selectedModel,
        status: "completed",
        attachments: original.attachments || [],
      },
      optimisticAssistant: {
        id: tempAsstId,
        parent_id: tempUserId,
        role: "assistant",
        content: "",
        thinking: "",
        thinking_duration_ms: 0,
        tool_events: [],
        model: state.selectedModel,
        status: "streaming",
        attachments: [],
      },
    });
  }

  async function handleRegenerateMessage(assistantMessageId) {
    const state = getState();
    if (state.stream.active || !state.activeConversationId) {
      return;
    }
    const target = state.messagesById[assistantMessageId];
    if (!target) {
      return;
    }
    const tempAsstId = `pending-regen-a-${Date.now()}`;

    await streamCtrl.runSseFlow({
      url: `/api/conversations/${encodeURIComponent(state.activeConversationId)}/regenerate`,
      payload: {
        message_id: assistantMessageId,
        model: state.selectedModel,
        think: state.thinkEnabled,
        tools: { ...state.tools },
      },
      optimisticUser: null,
      optimisticAssistant: {
        id: tempAsstId,
        parent_id: target.parent_id,
        role: "assistant",
        content: "",
        thinking: "",
        thinking_duration_ms: 0,
        tool_events: [],
        model: state.selectedModel,
        status: "streaming",
        attachments: [],
      },
    });
  }

  async function loadWorkspaceData() {
    try {
      const [settingsData] = await Promise.all([
        fetchSettings(),
        refreshHealth(),
        refreshModels(false),
        refreshConversations(""),
        refreshNotebookSources(),
        refreshDbConnections(),
      ]);
      if (settingsData?.settings) {
        const s = settingsData.settings;
        const models = getState().models;
        const preferred = models.some((m) => m.name === s.default_model)
          ? s.default_model
          : models[0]?.name || s.default_model;
        setState({
          settings: s,
          selectedModel: preferred,
          thinkEnabled: Boolean(s.think_default),
        });
      }
      if (getState().user?.role === "admin") {
        await refreshAdminUsers();
      }
      composer.focus();
    } catch (_err) {
      // Handled per call
    }
  }

  try {
    const me = await fetchAuthMe();
    setState({
      authLoaded: true,
      user: me.authenticated ? me.user : null,
      oidc: Object.freeze(me.oidc || { enabled: false, issuer_url: "", label: "SSO BPS" }),
    });
    if (me.authenticated && me.user) {
      await loadWorkspaceData();
    } else {
      await refreshHealth();
    }
  } catch (_err) {
    setState({ authLoaded: true, user: null });
  }

  authUi.render();
  sidebar.render();
  modelSelector.render();
  notebookPanel.render();
  chatView.renderFull();
  composer.syncControls();
}

document.addEventListener("DOMContentLoaded", bootstrap);
