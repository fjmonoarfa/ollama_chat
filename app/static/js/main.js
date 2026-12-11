/** Application bootstrap and event orchestration for Gemini-style Ollama Chat. */

import {
  clearAllConversations,
  consumeSseStream,
  deleteConversation,
  fetchConversationDetail,
  fetchConversations,
  fetchHealth,
  fetchModels,
  fetchSettings,
  resetSettings,
  saveSettings,
  stopStreamOnServer,
  updateConversation,
} from "./api.js";
import { initChatView } from "./chat_view.js";
import { initComposer } from "./composer.js";
import { initModelSelector } from "./model_selector.js";
import { initSettingsModal } from "./settings_modal.js";
import { initSidebar } from "./sidebar.js";
import { getState, setState, subscribe } from "./state.js";
import { buildActivePath, indexMessageTree, resolveLeaf } from "./tree.js";
import { showToast } from "./ui_helpers.js";

const THEME_STORAGE_KEY = "ollama_gemini_theme";

function appendMessageToTree(prevState, message) {
  const nextById = { ...prevState.messagesById, [message.id]: message };
  const pKey = message.parent_id || "__root__";
  const existingChildren = prevState.childrenByParent[pKey] || [];
  const nextChildren = existingChildren.includes(message.id)
    ? existingChildren
    : [...existingChildren, message.id];
  return {
    messagesById: nextById,
    childrenByParent: {
      ...prevState.childrenByParent,
      [pKey]: nextChildren,
    },
    activeLeafId: message.id,
  };
}

function replaceMessageIdInTree(prevState, oldId, newMessage) {
  const nextById = { ...prevState.messagesById };
  delete nextById[oldId];
  nextById[newMessage.id] = newMessage;

  const nextChildrenByParent = {};
  for (const [parentKey, list] of Object.entries(prevState.childrenByParent)) {
    const mappedKey = parentKey === oldId ? newMessage.id : parentKey;
    nextChildrenByParent[mappedKey] = list.map((id) => (id === oldId ? newMessage.id : id));
  }

  for (const [id, node] of Object.entries(nextById)) {
    if (node.parent_id === oldId) {
      nextById[id] = { ...node, parent_id: newMessage.id };
    }
  }

  return {
    messagesById: nextById,
    childrenByParent: nextChildrenByParent,
    activeLeafId: prevState.activeLeafId === oldId ? newMessage.id : prevState.activeLeafId,
  };
}

async function bootstrap() {
  const themeToggleBtn = document.getElementById("theme-toggle-btn");
  const tempChatBtn = document.getElementById("temp-chat-btn");
  const tempBanner = document.getElementById("temp-mode-banner");
  const exitTempBtn = document.getElementById("exit-temp-mode-btn");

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
    onOpenSettings: () => settingsModal.open(),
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
    onStartEdit: (msgId) => setState({ editingMessageId: msgId }),
    onCancelEdit: () => setState({ editingMessageId: null }),
    onSubmitEdit: handleEditMessage,
    onRegenerate: handleRegenerateMessage,
    onSwitchBranch: handleSwitchBranch,
  });

  const composer = initComposer({
    onSend: handleSendPrompt,
    onStop: handleStopStream,
    onToggleThink: () => {
      setState((prev) => ({ thinkEnabled: !prev.thinkEnabled }));
    },
  });

  const settingsModal = initSettingsModal({
    onTestConnection: refreshHealth,
    onSaveSettings: async (patch) => {
      try {
        const res = await saveSettings(patch);
        setState({
          settings: res.settings,
          selectedModel: res.settings.default_model || getState().selectedModel,
          thinkEnabled: Boolean(res.settings.think_default),
        });
        showToast("Pengaturan berhasil disimpan.", "success");
      } catch (err) {
        showToast(err.message, "error");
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
      } catch (err) {
        showToast(err.message, "error");
      }
    },
  });

  function syncTemporaryUi(state) {
    tempChatBtn.classList.toggle("is-active", state.temporaryMode);
    tempChatBtn.setAttribute("aria-pressed", String(state.temporaryMode));
    tempBanner.hidden = !state.temporaryMode;
  }

  subscribe((state, prev) => {
    if (state.conversations !== prev.conversations || state.activeConversationId !== prev.activeConversationId || state.temporaryMode !== prev.temporaryMode) {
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
    if (state.pendingAttachments !== prev.pendingAttachments) {
      composer.renderAttachments();
    }
    if (state.thinkEnabled !== prev.thinkEnabled || state.stream !== prev.stream) {
      composer.syncControls();
    }
    if (state.temporaryMode !== prev.temporaryMode) {
      syncTemporaryUi(state);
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
      handleStopStream();
    }
    setState({
      temporaryMode: enabled,
      activeConversationId: null,
      messagesById: {},
      childrenByParent: {},
      activeLeafId: null,
      editingMessageId: null,
    });
    composer.focus();
  }

  tempChatBtn.addEventListener("click", () => {
    setTemporaryMode(!getState().temporaryMode);
  });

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
      handleStopStream();
    }
    setState({
      activeConversationId: null,
      temporaryMode: false,
      messagesById: {},
      childrenByParent: {},
      activeLeafId: null,
      editingMessageId: null,
    });
    composer.focus();
  }

  async function refreshHealth() {
    try {
      const health = await fetchHealth();
      setState({ health });
    } catch (_err) {
      setState({
        health: { connected: false, error: "Gagal menghubungi API health." },
      });
    }
  }

  async function refreshModels(forceRefresh = false) {
    try {
      const data = await fetchModels(forceRefresh);
      const models = data.models || [];
      const currentSelected = getState().selectedModel;
      const stillExists = models.some((m) => m.name === currentSelected);
      const preferred = stillExists
        ? currentSelected
        : (models.find((m) => m.name === data.default_model)?.name || models[0]?.name || currentSelected);
      setState({ models, selectedModel: preferred });
      if (forceRefresh) {
        showToast(`${models.length} model Ollama dimuat.`, "success");
      }
    } catch (err) {
      showToast(err.message || "Gagal memuat daftar model Ollama.", "error");
    }
  }

  async function refreshConversations(query = "") {
    try {
      const data = await fetchConversations(query);
      setState({
        conversations: data.conversations || [],
        searchQuery: query,
      });
    } catch (err) {
      showToast(err.message || "Gagal memuat riwayat.", "error");
    }
  }

  async function openConversation(conversationId) {
    if (getState().stream.active) {
      await handleStopStream();
    }
    try {
      const data = await fetchConversationDetail(conversationId);
      const { messagesById, childrenByParent } = indexMessageTree(data.messages || []);
      setState({
        temporaryMode: false,
        activeConversationId: data.conversation.id,
        selectedModel: data.conversation.model || getState().selectedModel,
        messagesById,
        childrenByParent,
        activeLeafId: data.conversation.active_leaf_id,
        editingMessageId: null,
      });
      chatView.scrollToBottom(true);
    } catch (err) {
      showToast(err.message || "Gagal membuka obrolan.", "error");
    }
  }

  async function handleSwitchBranch(targetMessageId) {
    const state = getState();
    const leafId = resolveLeaf(state.messagesById, state.childrenByParent, targetMessageId);
    setState({ activeLeafId: leafId, editingMessageId: null });
    if (state.activeConversationId && !state.temporaryMode && leafId) {
      updateConversation(state.activeConversationId, { active_leaf_id: leafId }).catch(() => {});
    }
  }

  async function handleStopStream() {
    const stream = getState().stream;
    if (!stream.active) {
      return;
    }
    if (stream.streamId) {
      stopStreamOnServer(stream.streamId);
    }
    if (stream.abortController) {
      stream.abortController.abort();
    }
  }

  async function runSseFlow({ url, payload, optimisticUser, optimisticAssistant }) {
    const abortController = new AbortController();
    let currentUserId = optimisticUser ? optimisticUser.id : null;
    let currentAssistantId = optimisticAssistant.id;
    let targetConversationId = getState().activeConversationId;
    let thinkingStartedAt = 0;

    setState((prev) => {
      let next = prev;
      if (optimisticUser) {
        next = { ...next, ...appendMessageToTree(next, optimisticUser) };
      }
      next = { ...next, ...appendMessageToTree(next, optimisticAssistant) };
      return {
        ...next,
        editingMessageId: null,
        stream: Object.freeze({
          active: true,
          streamId: null,
          conversationId: targetConversationId,
          assistantMessageId: currentAssistantId,
          abortController,
          thinkingStartedAt: 0,
        }),
      };
    });
    chatView.renderFull();

    try {
      await consumeSseStream(url, payload, {
        signal: abortController.signal,
        onEvent: ({ event, data }) => {
          if (event === "meta") {
            targetConversationId = data.conversation_id || null;
            setState((prev) => {
              let updated = prev;
              if (currentUserId && data.user_message_id && currentUserId !== data.user_message_id) {
                const existingUser = updated.messagesById[currentUserId];
                if (existingUser) {
                  updated = {
                    ...updated,
                    ...replaceMessageIdInTree(updated, currentUserId, {
                      ...existingUser,
                      id: data.user_message_id,
                    }),
                  };
                  currentUserId = data.user_message_id;
                }
              }

              if (data.assistant_message_id && currentAssistantId !== data.assistant_message_id) {
                const existingAsst = updated.messagesById[currentAssistantId];
                if (existingAsst) {
                  updated = {
                    ...updated,
                    ...replaceMessageIdInTree(updated, currentAssistantId, {
                      ...existingAsst,
                      id: data.assistant_message_id,
                      parent_id: data.user_message_id || existingAsst.parent_id,
                    }),
                  };
                  currentAssistantId = data.assistant_message_id;
                }
              }

              return {
                ...updated,
                activeConversationId: data.temporary ? null : targetConversationId,
                stream: Object.freeze({
                  ...updated.stream,
                  streamId: data.stream_id || currentAssistantId,
                  conversationId: targetConversationId,
                  assistantMessageId: currentAssistantId,
                }),
              };
            });
            if (data.is_new_conversation && !data.temporary) {
              refreshConversations(getState().searchQuery);
            }
          } else if (event === "thinking") {
            if (!thinkingStartedAt) {
              thinkingStartedAt = Date.now();
              setState((prev) => ({
                stream: Object.freeze({ ...prev.stream, thinkingStartedAt }),
              }));
            }
            const delta = data.delta || "";
            setState((prev) => {
              const target = prev.messagesById[currentAssistantId];
              if (!target) {
                return {};
              }
              return {
                messagesById: {
                  ...prev.messagesById,
                  [currentAssistantId]: {
                    ...target,
                    thinking: (target.thinking || "") + delta,
                  },
                },
              };
            });
            chatView.scheduleStreamingPatch(currentAssistantId);
          } else if (event === "content") {
            const delta = data.delta || "";
            setState((prev) => {
              const target = prev.messagesById[currentAssistantId];
              if (!target) {
                return {};
              }
              return {
                messagesById: {
                  ...prev.messagesById,
                  [currentAssistantId]: {
                    ...target,
                    content: (target.content || "") + delta,
                  },
                },
              };
            });
            chatView.scheduleStreamingPatch(currentAssistantId);
          } else if (event === "done") {
            const metrics = data.metrics || {};
            setState((prev) => {
              const target = prev.messagesById[currentAssistantId];
              if (!target) {
                return {};
              }
              return {
                messagesById: {
                  ...prev.messagesById,
                  [currentAssistantId]: {
                    ...target,
                    status: data.status || "completed",
                    thinking_duration_ms: data.thinking_duration_ms || target.thinking_duration_ms || 0,
                    prompt_tokens: metrics.prompt_tokens ?? target.prompt_tokens,
                    eval_tokens: metrics.eval_tokens ?? target.eval_tokens,
                    eval_duration_ms: metrics.eval_duration_ms ?? target.eval_duration_ms,
                    tokens_per_sec: metrics.tokens_per_sec ?? target.tokens_per_sec,
                  },
                },
              };
            });
          } else if (event === "error") {
            setState((prev) => {
              const target = prev.messagesById[currentAssistantId];
              if (!target) {
                return {};
              }
              return {
                messagesById: {
                  ...prev.messagesById,
                  [currentAssistantId]: {
                    ...target,
                    status: "error",
                    error_message: data.message || "Terjadi galat saat streaming.",
                  },
                },
              };
            });
            showToast(data.message || "Gagal menerima respons model.", "error");
          }
        },
      });
    } catch (err) {
      const isAbort = err?.name === "AbortError";
      setState((prev) => {
        const target = prev.messagesById[currentAssistantId];
        if (!target) {
          return {};
        }
        return {
          messagesById: {
            ...prev.messagesById,
            [currentAssistantId]: {
              ...target,
              status: isAbort ? "stopped" : "error",
              error_message: isAbort ? null : (err.message || "Koneksi streaming terputus."),
            },
          },
        };
      });
      if (!isAbort) {
        showToast(err.message || "Gagal mengirim pesan.", "error");
      }
    } finally {
      chatView.stopThinkingClock();
      setState({
        stream: Object.freeze({
          active: false,
          streamId: null,
          conversationId: null,
          assistantMessageId: null,
          abortController: null,
          thinkingStartedAt: 0,
        }),
      });
      chatView.renderFull();
      if (!getState().temporaryMode) {
        refreshConversations(getState().searchQuery);
      }
      refreshHealth();
    }
  }

  async function handleSendPrompt(content, attachments) {
    const state = getState();
    const parentId = state.activeLeafId;
    const tempUserId = `pending-u-${Date.now()}`;
    const tempAsstId = `pending-a-${Date.now()}`;

    const apiAttachments = (attachments || []).map((att) => ({
      name: att.name,
      kind: att.kind,
      mime_type: att.mime_type,
      text_content: att.kind === "text" ? att.text_content : null,
      data_base64: att.kind === "image" ? att.data_base64 : null,
    }));

    const payload = {
      conversation_id: state.temporaryMode ? null : state.activeConversationId,
      parent_id: state.temporaryMode ? null : parentId,
      model: state.selectedModel,
      content,
      think: state.thinkEnabled,
      temporary: state.temporaryMode,
      attachments: apiAttachments,
    };

    if (state.temporaryMode) {
      const priorPath = buildActivePath(state.messagesById, state.childrenByParent, state.activeLeafId);
      payload.ephemeral_history = priorPath
        .filter((m) => m.content && m.content.trim())
        .map((m) => ({ role: m.role, content: m.content }));
    }

    await runSseFlow({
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
        model: state.selectedModel,
        status: "streaming",
        attachments: [],
      },
    });
  }

  async function handleEditMessage(messageId, newContent) {
    const state = getState();
    const original = state.messagesById[messageId];
    if (!original) {
      return;
    }
    const tempUserId = `pending-edit-u-${Date.now()}`;
    const tempAsstId = `pending-edit-a-${Date.now()}`;

    await runSseFlow({
      url: `/api/messages/${encodeURIComponent(messageId)}/edit`,
      payload: {
        content: newContent,
        model: state.selectedModel,
        think: state.thinkEnabled,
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
        model: state.selectedModel,
        status: "streaming",
        attachments: [],
      },
    });
  }

  async function handleRegenerateMessage(assistantMessageId) {
    const state = getState();
    const target = state.messagesById[assistantMessageId];
    if (!target || !state.activeConversationId) {
      return;
    }
    const tempAsstId = `pending-regen-a-${Date.now()}`;

    await runSseFlow({
      url: `/api/conversations/${encodeURIComponent(state.activeConversationId)}/regenerate`,
      payload: {
        message_id: assistantMessageId,
        model: state.selectedModel,
        think: state.thinkEnabled,
      },
      optimisticUser: null,
      optimisticAssistant: {
        id: tempAsstId,
        parent_id: target.parent_id,
        role: "assistant",
        content: "",
        thinking: "",
        thinking_duration_ms: 0,
        model: state.selectedModel,
        status: "streaming",
        attachments: [],
      },
    });
  }

  // Initial parallel bootstrap
  try {
    const [settingsData] = await Promise.all([
      fetchSettings(),
      refreshHealth(),
      refreshModels(false),
      refreshConversations(""),
    ]);
    if (settingsData?.settings) {
      const s = settingsData.settings;
      const models = getState().models;
      const preferredModel = models.some((m) => m.name === s.default_model)
        ? s.default_model
        : (models[0]?.name || s.default_model);
      setState({
        settings: s,
        selectedModel: preferredModel,
        thinkEnabled: Boolean(s.think_default),
      });
    }
  } catch (_err) {
    // Individual refresh handlers already show user-friendly notices
  }

  sidebar.render();
  modelSelector.render();
  chatView.renderFull();
  composer.syncControls();
  composer.focus();
}

document.addEventListener("DOMContentLoaded", bootstrap);
