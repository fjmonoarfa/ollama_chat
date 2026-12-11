/** Pure DOM builders for user/assistant turns, thinking accordion, tool traces, and branch pager. */

import { renderSafeMarkdownInto } from "./markdown.js";
import { getSiblingInfo } from "./tree.js";
import { copyTextToClipboard, formatBytes, formatDurationSeconds, showToast } from "./ui_helpers.js";

const SVG_NS = "http://www.w3.org/2000/svg";
const SPARKLE_PATH = "M14 2C14.8 9.2 18.8 13.2 26 14C18.8 14.8 14.8 18.8 14 26C13.2 18.8 9.2 14.8 2 14C9.2 13.2 13.2 9.2 14 2Z";
const SAFE_DATA_IMAGE_RE = /^data:image\/(?:png|jpeg|gif|webp);base64,[A-Za-z0-9+/=]+$/;
const SAFE_ATTACHMENT_URL_RE = /^\/api\/attachments\/[a-f0-9]{32}$/;

export function safeImageSrc(att) {
  const candidate = att.preview_url || att.preview_data_url || "";
  return SAFE_ATTACHMENT_URL_RE.test(candidate) || SAFE_DATA_IMAGE_RE.test(candidate) ? candidate : "";
}

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) {
    node.className = className;
  }
  if (text !== undefined) {
    node.textContent = text;
  }
  return node;
}

function actionButton(label, onClick) {
  const btn = el("button", "msg-action-btn", label);
  btn.type = "button";
  btn.addEventListener("click", onClick);
  return btn;
}

function copyAction(getText, successMsg) {
  return actionButton("Salin", async () => {
    const ok = await copyTextToClipboard(getText());
    showToast(ok ? successMsg : "Gagal menyalin.", ok ? "success" : "error");
  });
}

function createSparkleAvatar(streaming) {
  const wrap = el("div", streaming ? "assistant-avatar is-streaming" : "assistant-avatar");
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("viewBox", "0 0 28 28");
  svg.setAttribute("width", "24");
  svg.setAttribute("height", "24");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(SVG_NS, "path");
  path.setAttribute("fill", "url(#sparkle-grad)");
  path.setAttribute("d", SPARKLE_PATH);
  svg.appendChild(path);
  wrap.appendChild(svg);
  return wrap;
}

function createBranchPager(childrenByParent, msg, onSwitchBranch, disabled) {
  const { siblings, index, total } = getSiblingInfo(childrenByParent, msg);
  if (total <= 1) {
    return null;
  }
  const pager = el("div", "branch-pager");
  const makeBtn = (label, title, targetIdx) => {
    const btn = el("button", "branch-btn", label);
    btn.type = "button";
    btn.title = title;
    btn.disabled = disabled || targetIdx < 0 || targetIdx >= total;
    btn.addEventListener("click", () => onSwitchBranch(siblings[targetIdx]));
    return btn;
  };
  pager.append(
    makeBtn("‹", "Versi sebelumnya", index - 1),
    el("span", "", `${index + 1} / ${total}`),
    makeBtn("›", "Versi berikutnya", index + 1)
  );
  return pager;
}

function createAttachmentRow(attachments) {
  const row = el("div", "user-attachments");
  for (const att of attachments) {
    const src = att.kind === "image" ? safeImageSrc(att) : "";
    if (src) {
      const img = el("img", "msg-att-thumb");
      img.src = src;
      img.alt = att.name;
      img.loading = "lazy";
      row.appendChild(img);
    } else {
      row.appendChild(el("span", "msg-att-chip", `${att.name} (${formatBytes(att.size_bytes)})`));
    }
  }
  return row;
}

function createInlineEditor(msg, callbacks) {
  const box = el("div", "inline-edit-box");
  const textarea = el("textarea", "inline-edit-textarea");
  textarea.value = msg.content;

  const cancelBtn = el("button", "btn-secondary btn-sm", "Batal");
  cancelBtn.type = "button";
  cancelBtn.addEventListener("click", () => callbacks.onCancelEdit());

  const saveBtn = el("button", "btn-primary btn-sm", "Kirim ulang");
  saveBtn.type = "button";
  saveBtn.addEventListener("click", () => {
    const nextText = textarea.value.trim();
    if (nextText) {
      callbacks.onSubmitEdit(msg.id, nextText);
    }
  });

  const actions = el("div", "inline-edit-actions");
  actions.append(cancelBtn, saveBtn);
  box.append(textarea, actions);
  window.setTimeout(() => textarea.focus(), 0);
  return box;
}

export function createUserTurn(msg, state, callbacks) {
  const turn = el("article", "message-turn role-user");
  turn.dataset.messageId = msg.id;
  const streaming = state.stream.active;

  if (msg.attachments && msg.attachments.length > 0) {
    turn.appendChild(createAttachmentRow(msg.attachments));
  }
  if (state.editingMessageId === msg.id && !streaming) {
    turn.appendChild(createInlineEditor(msg, callbacks));
    return turn;
  }
  if (msg.content) {
    turn.appendChild(el("div", "user-bubble", msg.content));
  }

  const actions = el("div", "message-actions");
  const pager = createBranchPager(state.childrenByParent, msg, callbacks.onSwitchBranch, streaming);
  if (pager) {
    actions.appendChild(pager);
  }
  actions.appendChild(copyAction(() => msg.content, "Pesan disalin."));
  if (!state.temporaryMode && !streaming) {
    actions.appendChild(actionButton("Edit", () => callbacks.onStartEdit(msg.id)));
  }
  turn.appendChild(actions);
  return turn;
}

function thinkingLabelText(msg, activelyThinking) {
  if (activelyThinking) {
    return "Sedang berpikir...";
  }
  return msg.thinking_duration_ms > 0
    ? `Proses berpikir · ${formatDurationSeconds(msg.thinking_duration_ms)}`
    : "Proses berpikir";
}

function createThinkingBox(msg, isLiveStreaming) {
  const hasThinking = Boolean(msg.thinking && msg.thinking.trim());
  const activelyThinking = isLiveStreaming && hasThinking && !msg.content;

  const box = el("div", activelyThinking ? "thinking-box is-open" : "thinking-box");
  box.hidden = !hasThinking;

  const toggle = el("button", "thinking-toggle");
  toggle.type = "button";
  toggle.setAttribute("aria-expanded", String(activelyThinking));

  const dot = el("span", "thinking-pulse-dot");
  dot.hidden = !activelyThinking;
  toggle.append(dot, el("span", "thinking-label", thinkingLabelText(msg, activelyThinking)), el("span", "thinking-chevron", "▾"));

  const body = el("div", "thinking-content", msg.thinking || "");
  body.hidden = !activelyThinking;

  toggle.addEventListener("click", () => {
    const open = box.classList.toggle("is-open");
    toggle.setAttribute("aria-expanded", String(open));
    body.hidden = !open;
  });

  box.append(toggle, body);
  return box;
}

export function renderToolTracesInto(container, toolEvents) {
  const events = toolEvents || [];
  container.hidden = events.length === 0;
  container.textContent = "";

  for (const ev of events) {
    const item = el("div", "tool-trace-item");
    const toggle = el("button", "tool-trace-toggle");
    toggle.type = "button";
    toggle.setAttribute("aria-expanded", "false");

    const name = el("span", "tool-trace-name", `Tool: ${ev.name || "?"}`);
    const statusText = ev.pending ? "Berjalan..." : ev.ok ? "Sukses" : "Gagal";
    const statusCls = ev.pending ? "pill-badge pill-neutral" : ev.ok ? "tool-trace-status is-ok" : "tool-trace-status is-err";
    const badge = el("span", statusCls, statusText);

    const body = el("div", "tool-trace-body");
    body.hidden = true;
    const argsStr = JSON.stringify(ev.arguments || {}, null, 2);
    body.textContent = ev.preview ? `Argumen:\n${argsStr}\n\nHasil:\n${ev.preview}` : `Argumen:\n${argsStr}`;

    toggle.addEventListener("click", () => {
      const open = body.hidden;
      body.hidden = !open;
      toggle.setAttribute("aria-expanded", String(open));
    });

    toggle.append(name, badge);
    item.append(toggle, body);
    container.appendChild(item);
  }
}

function createStatusNote(msg) {
  if (msg.status === "stopped") {
    return el("div", "msg-status-note", "Generasi dihentikan oleh pengguna.");
  }
  if (msg.status === "error" && msg.error_message) {
    return el("div", "msg-error-banner", msg.error_message);
  }
  return null;
}

function metricsText(msg, getModelName) {
  const parts = [];
  const name = getModelName(msg.model);
  if (name) {
    parts.push(name);
  }
  if (msg.tokens_per_sec) {
    parts.push(`${msg.tokens_per_sec} tok/dtk`);
  }
  if (msg.eval_tokens) {
    parts.push(`${msg.eval_tokens} token`);
  }
  return parts.join(" · ");
}

function createAssistantActions(msg, state, callbacks) {
  const actions = el("div", "message-actions");
  const streaming = state.stream.active;
  const pager = createBranchPager(state.childrenByParent, msg, callbacks.onSwitchBranch, streaming);
  if (pager) {
    actions.appendChild(pager);
  }
  actions.appendChild(copyAction(() => msg.content || "", "Jawaban disalin."));
  if (!state.temporaryMode && !streaming) {
    actions.appendChild(actionButton("Buat ulang", () => callbacks.onRegenerate(msg.id)));
  }
  const metrics = metricsText(msg, callbacks.getModelName);
  if (metrics) {
    actions.appendChild(el("span", "metrics-badge", metrics));
  }
  return actions;
}

export function createAssistantTurn(msg, state, callbacks) {
  const isThisStreaming = state.stream.active && state.stream.assistantMessageId === msg.id;
  const turn = el("article", "message-turn role-assistant");
  turn.dataset.messageId = msg.id;

  const body = el("div", "assistant-body");
  body.appendChild(createThinkingBox(msg, isThisStreaming));

  const toolsContainer = el("div", "tools-trace-list");
  renderToolTracesInto(toolsContainer, msg.tool_events);
  body.appendChild(toolsContainer);

  const md = el("div", "markdown-body");
  if (msg.content) {
    renderSafeMarkdownInto(md, msg.content, { highlightCode: !isThisStreaming });
  } else if (isThisStreaming && !msg.thinking && (!msg.tool_events || msg.tool_events.length === 0)) {
    md.appendChild(el("div", "stream-placeholder", "Menghubungkan ke model Ollama..."));
  }
  body.appendChild(md);

  const note = createStatusNote(msg);
  if (note) {
    body.appendChild(note);
  }
  if (!isThisStreaming) {
    body.appendChild(createAssistantActions(msg, state, callbacks));
  }

  const row = el("div", "assistant-row");
  row.append(createSparkleAvatar(isThisStreaming), body);
  turn.appendChild(row);
  return turn;
}
