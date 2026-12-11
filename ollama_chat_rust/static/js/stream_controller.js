/** SSE streaming lifecycle controller with monotonic runId and optimistic rollback. */

import { consumeSseStream, stopStreamOnServer } from "./api.js";
import { getState, IDLE_STREAM, setState } from "./state.js";
import { appendMessage, patchMessage, renameMessage, snapshotTree } from "./tree_mutations.js";
import { showToast } from "./ui_helpers.js";

let nextRunSeq = 1;

export function createStreamController({ chatView, onConversationsChanged, onHealthChanged }) {
  async function stopActiveStream() {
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
    if (getState().stream.active) {
      return;
    }

    const runId = nextRunSeq++;
    const abortController = new AbortController();
    const rollbackTree = snapshotTree(getState());

    let metaReceived = false;
    let currentUserId = optimisticUser ? optimisticUser.id : null;
    let currentAssistantId = optimisticAssistant.id;
    let thinkingStartedAt = 0;

    setState((prev) => {
      let tree = snapshotTree(prev);
      if (optimisticUser) {
        tree = appendMessage(tree, optimisticUser);
      }
      tree = appendMessage(tree, optimisticAssistant);
      return {
        ...tree,
        editingMessageId: null,
        stream: Object.freeze({
          active: true,
          runId,
          streamId: null,
          conversationId: prev.activeConversationId,
          assistantMessageId: currentAssistantId,
          abortController,
          thinkingStartedAt: 0,
        }),
      };
    });

    const isCurrentRun = () => getState().stream.runId === runId;

    const handleMeta = (data) => {
      metaReceived = true;
      const targetConvId = data.conversation_id || null;
      const prevUserId = currentUserId;
      const prevAsstId = currentAssistantId;
      const nextUserId = data.user_message_id || prevUserId;
      const nextAsstId = data.assistant_message_id || prevAsstId;

      setState((prev) => {
        if (prev.stream.runId !== runId) {
          return null;
        }
        let tree = snapshotTree(prev);
        if (prevUserId && nextUserId && prevUserId !== nextUserId) {
          tree = renameMessage(tree, prevUserId, nextUserId);
        }
        if (nextAsstId && prevAsstId !== nextAsstId) {
          tree = renameMessage(tree, prevAsstId, nextAsstId, {
            parent_id: nextUserId || tree.messagesById[prevAsstId]?.parent_id,
          });
        }
        return {
          ...tree,
          activeConversationId: data.temporary ? null : targetConvId,
          stream: Object.freeze({
            ...prev.stream,
            streamId: data.stream_id || nextAsstId,
            conversationId: targetConvId,
            assistantMessageId: nextAsstId,
          }),
        };
      });

      currentUserId = nextUserId;
      currentAssistantId = nextAsstId;
      if (data.is_new_conversation && !data.temporary) {
        onConversationsChanged();
      }
    };

    const handleThinking = (delta) => {
      if (!thinkingStartedAt) {
        thinkingStartedAt = Date.now();
        setState((prev) =>
          prev.stream.runId === runId
            ? { stream: Object.freeze({ ...prev.stream, thinkingStartedAt }) }
            : null
        );
      }
      setState((prev) => {
        if (prev.stream.runId !== runId) {
          return null;
        }
        const messagesById = patchMessage(prev.messagesById, currentAssistantId, (m) => ({
          thinking: (m.thinking || "") + delta,
        }));
        return messagesById ? { messagesById } : null;
      });
      if (isCurrentRun()) {
        chatView.scheduleStreamingPatch(currentAssistantId);
      }
    };

    const handleToolCall = (data) => {
      setState((prev) => {
        if (prev.stream.runId !== runId) {
          return null;
        }
        const messagesById = patchMessage(prev.messagesById, currentAssistantId, (m) => ({
          tool_events: [
            ...(m.tool_events || []),
            { name: data.name, arguments: data.arguments || {}, pending: true },
          ],
        }));
        return messagesById ? { messagesById } : null;
      });
      if (isCurrentRun()) {
        chatView.scheduleStreamingPatch(currentAssistantId);
      }
    };

    const handleToolResult = (data) => {
      setState((prev) => {
        if (prev.stream.runId !== runId) {
          return null;
        }
        const messagesById = patchMessage(prev.messagesById, currentAssistantId, (m) => {
          const existing = [...(m.tool_events || [])];
          const idx = existing.findIndex((ev) => ev.pending && ev.name === data.name);
          const resolved = { ...data, pending: false };
          if (idx !== -1) {
            existing[idx] = resolved;
          } else {
            existing.push(resolved);
          }
          return { tool_events: existing };
        });
        return messagesById ? { messagesById } : null;
      });
      if (isCurrentRun()) {
        chatView.scheduleStreamingPatch(currentAssistantId);
      }
    };

    const handleContent = (delta) => {
      setState((prev) => {
        if (prev.stream.runId !== runId) {
          return null;
        }
        const messagesById = patchMessage(prev.messagesById, currentAssistantId, (m) => ({
          content: (m.content || "") + delta,
        }));
        return messagesById ? { messagesById } : null;
      });
      if (isCurrentRun()) {
        chatView.scheduleStreamingPatch(currentAssistantId);
      }
    };

    const handleDone = (data) => {
      const metrics = data.metrics || {};
      setState((prev) => {
        if (prev.stream.runId !== runId) {
          return null;
        }
        const messagesById = patchMessage(prev.messagesById, currentAssistantId, (m) => ({
          status: data.status || "completed",
          thinking_duration_ms: data.thinking_duration_ms || m.thinking_duration_ms || 0,
          prompt_tokens: metrics.prompt_tokens ?? m.prompt_tokens,
          eval_tokens: metrics.eval_tokens ?? m.eval_tokens,
          eval_duration_ms: metrics.eval_duration_ms ?? m.eval_duration_ms,
          tokens_per_sec: metrics.tokens_per_sec ?? m.tokens_per_sec,
        }));
        return messagesById ? { messagesById } : null;
      });
    };

    const handleErrorEvent = (data) => {
      setState((prev) => {
        if (prev.stream.runId !== runId) {
          return null;
        }
        const messagesById = patchMessage(prev.messagesById, currentAssistantId, () => ({
          status: "error",
          error_message: data.message || "Terjadi galat saat streaming.",
        }));
        return messagesById ? { messagesById } : null;
      });
      showToast(data.message || "Gagal menerima respons model.", "error");
    };

    try {
      await consumeSseStream(url, payload, {
        signal: abortController.signal,
        onEvent: ({ event, data }) => {
          if (!isCurrentRun()) {
            return;
          }
          if (event === "meta") {
            handleMeta(data);
          } else if (event === "thinking") {
            handleThinking(data.delta || "");
          } else if (event === "tool_call") {
            handleToolCall(data);
          } else if (event === "tool_result") {
            handleToolResult(data);
          } else if (event === "content") {
            handleContent(data.delta || "");
          } else if (event === "done") {
            handleDone(data);
          } else if (event === "error") {
            handleErrorEvent(data);
          }
        },
      });
    } catch (err) {
      const isAbort = err?.name === "AbortError";
      if (!metaReceived) {
        if (isCurrentRun()) {
          setState(rollbackTree);
        }
      } else if (isCurrentRun()) {
        setState((prev) => {
          const messagesById = patchMessage(prev.messagesById, currentAssistantId, () => ({
            status: isAbort ? "stopped" : "error",
            error_message: isAbort ? null : err.message || "Koneksi streaming terputus.",
          }));
          return messagesById ? { messagesById } : null;
        });
      }
      if (!isAbort) {
        showToast(err.message || "Gagal mengirim pesan.", "error");
      }
    } finally {
      if (isCurrentRun()) {
        chatView.stopThinkingClock();
        setState({ stream: IDLE_STREAM });
        chatView.renderFull();
        if (!getState().temporaryMode) {
          onConversationsChanged();
        }
        onHealthChanged();
      }
    }
  }

  return { runSseFlow, stopActiveStream };
}
