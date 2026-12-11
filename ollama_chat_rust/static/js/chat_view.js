/** Chat viewport: full render of active branch, throttled live streaming patches, smart auto-scroll. */

import { createAssistantTurn, createUserTurn, renderToolTracesInto } from "./message_builders.js";
import { renderSafeMarkdownInto } from "./markdown.js";
import { getState } from "./state.js";
import { buildActivePath } from "./tree.js";
import { formatDurationSeconds } from "./ui_helpers.js";

const STREAM_PATCH_INTERVAL_MS = 70;
const NEAR_BOTTOM_PX = 95;

function getFriendlyModelName(modelId) {
  const found = getState().models.find((m) => m.name === modelId);
  return found ? found.display_name : (modelId || "").split("/").pop() || "";
}

function findTurn(listEl, messageId) {
  return listEl.querySelector(`[data-message-id="${CSS.escape(messageId)}"]`);
}

export function initChatView(callbacks) {
  const scrollContainer = document.getElementById("chat-scroll");
  const welcomeHero = document.getElementById("welcome-hero");
  const messageList = document.getElementById("message-list");
  const scrollBottomBtn = document.getElementById("scroll-bottom-btn");
  const suggestionGrid = document.getElementById("suggestion-grid");

  const builderCallbacks = { ...callbacks, getModelName: getFriendlyModelName };
  let autoScrollEnabled = true;
  let patchTimer = 0;
  let rafHandle = 0;
  let thinkingClock = 0;

  const isNearBottom = () =>
    scrollContainer.scrollHeight - scrollContainer.scrollTop - scrollContainer.clientHeight < NEAR_BOTTOM_PX;

  function scrollToBottom(instant = false) {
    scrollContainer.scrollTo({ top: scrollContainer.scrollHeight, behavior: instant ? "auto" : "smooth" });
    autoScrollEnabled = true;
    scrollBottomBtn.hidden = true;
  }

  scrollContainer.addEventListener("scroll", () => {
    const near = isNearBottom();
    autoScrollEnabled = near;
    scrollBottomBtn.hidden = near || messageList.hidden;
  });
  scrollBottomBtn.addEventListener("click", () => scrollToBottom(false));
  suggestionGrid.addEventListener("click", (ev) => {
    const card = ev.target.closest(".suggestion-card[data-prompt]");
    if (card) {
      callbacks.onSuggestionClick(card.dataset.prompt);
    }
  });

  function cancelStreamingPatch() {
    if (patchTimer) {
      window.clearTimeout(patchTimer);
      patchTimer = 0;
    }
    if (rafHandle) {
      window.cancelAnimationFrame(rafHandle);
      rafHandle = 0;
    }
  }

  function stopThinkingClock() {
    if (thinkingClock) {
      window.clearInterval(thinkingClock);
      thinkingClock = 0;
    }
  }

  function renderFull() {
    cancelStreamingPatch();
    const state = getState();
    const path = buildActivePath(state.messagesById, state.childrenByParent, state.activeLeafId);
    if (path.length === 0) {
      welcomeHero.hidden = false;
      messageList.hidden = true;
      messageList.textContent = "";
      scrollBottomBtn.hidden = true;
      return;
    }
    welcomeHero.hidden = true;
    messageList.hidden = false;
    const fragment = document.createDocumentFragment();
    for (const msg of path) {
      fragment.appendChild(
        msg.role === "user" ? createUserTurn(msg, state, builderCallbacks) : createAssistantTurn(msg, state, builderCallbacks)
      );
    }
    messageList.replaceChildren(fragment);
    if (autoScrollEnabled) {
      scrollToBottom(true);
    }
  }

  function startThinkingClock(messageId, startedAt) {
    stopThinkingClock();
    thinkingClock = window.setInterval(() => {
      const state = getState();
      const msg = state.messagesById[messageId];
      const label = findTurn(messageList, messageId)?.querySelector(".thinking-label");
      if (!label || !msg || !state.stream.active || msg.content) {
        stopThinkingClock();
        return;
      }
      label.textContent = `Sedang berpikir... ${formatDurationSeconds(Math.max(100, Date.now() - startedAt))}`;
    }, 200);
  }

  function patchThinking(turn, msg, stream) {
    const box = turn.querySelector(".thinking-box");
    const content = turn.querySelector(".thinking-content");
    if (!msg.thinking || !box || !content) {
      return;
    }
    const firstReveal = box.hidden;
    box.hidden = false;
    content.textContent = msg.thinking;
    if (firstReveal && !msg.content) {
      box.classList.add("is-open");
      content.hidden = false;
      box.querySelector(".thinking-toggle")?.setAttribute("aria-expanded", "true");
      const dot = turn.querySelector(".thinking-pulse-dot");
      if (dot) {
        dot.hidden = false;
      }
      startThinkingClock(msg.id, stream.thinkingStartedAt || Date.now());
    }
    content.scrollTop = content.scrollHeight;
  }

  function collapseThinkingOnAnswer(turn, msg, stream) {
    const box = turn.querySelector(".thinking-box");
    const dot = turn.querySelector(".thinking-pulse-dot");
    if (!box || box.hidden || !dot || dot.hidden) {
      return;
    }
    dot.hidden = true;
    stopThinkingClock();
    const dur = stream.thinkingStartedAt ? Date.now() - stream.thinkingStartedAt : msg.thinking_duration_ms;
    const label = turn.querySelector(".thinking-label");
    if (label) {
      label.textContent = `Proses berpikir · ${formatDurationSeconds(dur)}`;
    }
    box.classList.remove("is-open");
    box.querySelector(".thinking-toggle")?.setAttribute("aria-expanded", "false");
    const content = turn.querySelector(".thinking-content");
    if (content) {
      content.hidden = true;
    }
  }

  function applyStreamingPatch(messageId) {
    const state = getState();
    const msg = state.messagesById[messageId];
    const turn = msg ? findTurn(messageList, messageId) : null;
    if (!msg || !turn) {
      return;
    }
    patchThinking(turn, msg, state.stream);

    const toolsWrap = turn.querySelector(".tools-trace-list");
    const toolSig = JSON.stringify(msg.tool_events || []);
    if (toolsWrap && toolsWrap.dataset.sig !== toolSig) {
      renderToolTracesInto(toolsWrap, msg.tool_events);
      toolsWrap.dataset.sig = toolSig;
    }

    const md = turn.querySelector(".markdown-body");
    if (msg.content && md && md.dataset.renderedLength !== String(msg.content.length)) {
      collapseThinkingOnAnswer(turn, msg, state.stream);
      renderSafeMarkdownInto(md, msg.content, { highlightCode: false });
      md.dataset.renderedLength = String(msg.content.length);
    }
    if (autoScrollEnabled) {
      scrollToBottom(true);
    }
  }

  function scheduleStreamingPatch(messageId) {
    if (patchTimer || rafHandle) {
      return;
    }
    patchTimer = window.setTimeout(() => {
      patchTimer = 0;
      rafHandle = window.requestAnimationFrame(() => {
        rafHandle = 0;
        applyStreamingPatch(messageId);
      });
    }, STREAM_PATCH_INTERVAL_MS);
  }

  return { renderFull, scheduleStreamingPatch, cancelStreamingPatch, stopThinkingClock, scrollToBottom };
}
