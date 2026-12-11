/** Floating Gemini pill composer: auto-grow textarea, attachments, thinking & tool pills, Send/Stop. */

import { getSelectedModelInfo, getState, setState } from "./state.js";
import { formatBytes, showToast } from "./ui_helpers.js";

const MAX_FILES = 5;
const MAX_TEXT_BYTES = 512 * 1024;
const MAX_IMAGE_BYTES = 5 * 1024 * 1024;
const ALLOWED_IMAGE_MIMES = new Set(["image/png", "image/jpeg", "image/gif", "image/webp"]);

function readFileAsText(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ""));
    reader.onerror = () => reject(new Error(`Gagal membaca file ${file.name}.`));
    reader.readAsText(file, "utf-8");
  });
}

function readFileAsDataUrl(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ""));
    reader.onerror = () => reject(new Error(`Gagal membaca gambar ${file.name}.`));
    reader.readAsDataURL(file);
  });
}

export function initComposer({ onSend, onStop, onToggleThink, onToggleTool }) {
  const composerBox = document.getElementById("composer-box");
  const growWrap = document.getElementById("textarea-grow-wrap");
  const promptInput = document.getElementById("prompt-input");
  const fileInput = document.getElementById("file-input");
  const attachBtn = document.getElementById("attach-btn");
  const attachmentStrip = document.getElementById("attachment-strip");
  const visionWarning = document.getElementById("vision-warning-banner");
  const thinkToggleBtn = document.getElementById("think-toggle-btn");
  const toolNotebookBtn = document.getElementById("tool-notebook-btn");
  const toolDbBtn = document.getElementById("tool-database-btn");
  const toolNetBtn = document.getElementById("tool-internet-btn");
  const toolLanBtn = document.getElementById("tool-lan-btn");
  const sendStopBtn = document.getElementById("send-stop-btn");

  function syncGrow() {
    growWrap.dataset.replicatedValue = promptInput.value;
    syncControls();
  }

  function syncToolPill(btn, active) {
    btn.classList.toggle("is-active", Boolean(active));
    btn.setAttribute("aria-pressed", String(Boolean(active)));
  }

  function syncControls() {
    const state = getState();
    const model = getSelectedModelInfo(state);
    const hasInput = promptInput.value.trim().length > 0 || state.pendingAttachments.length > 0;

    if (state.stream.active) {
      sendStopBtn.disabled = false;
      sendStopBtn.classList.add("is-streaming");
      sendStopBtn.title = "Hentikan generasi";
      sendStopBtn.setAttribute("aria-label", "Hentikan generasi");
    } else {
      sendStopBtn.classList.remove("is-streaming");
      sendStopBtn.disabled = !hasInput;
      sendStopBtn.title = "Kirim pesan";
      sendStopBtn.setAttribute("aria-label", "Kirim pesan");
    }

    const supportsThinking = model ? model.supports_thinking : true;
    thinkToggleBtn.hidden = !supportsThinking;
    syncToolPill(thinkToggleBtn, state.thinkEnabled);

    const supportsTools = model ? model.supports_tools : true;
    toolDbBtn.hidden = !supportsTools;
    toolNetBtn.hidden = !supportsTools;
    toolLanBtn.hidden = !supportsTools;

    syncToolPill(toolNotebookBtn, state.tools.notebook);
    syncToolPill(toolDbBtn, state.tools.database);
    syncToolPill(toolNetBtn, state.tools.internet);
    syncToolPill(toolLanBtn, state.tools.lan);

    const hasImage = state.pendingAttachments.some((item) => item.kind === "image");
    const supportsVision = model ? model.supports_vision : false;
    visionWarning.hidden = !(hasImage && !supportsVision);
  }

  function renderAttachments() {
    const { pendingAttachments } = getState();
    attachmentStrip.textContent = "";
    attachmentStrip.hidden = pendingAttachments.length === 0;

    pendingAttachments.forEach((att, idx) => {
      const chip = document.createElement("div");
      chip.className = "pending-att-chip";

      if (att.kind === "image" && att.preview_data_url) {
        const thumb = document.createElement("img");
        thumb.className = "pending-att-thumb";
        thumb.src = att.preview_data_url;
        thumb.alt = att.name;
        chip.appendChild(thumb);
      }

      const label = document.createElement("span");
      label.textContent = `${att.name} (${formatBytes(att.size_bytes)})`;

      const removeBtn = document.createElement("button");
      removeBtn.type = "button";
      removeBtn.className = "pending-att-remove";
      removeBtn.textContent = "×";
      removeBtn.setAttribute("aria-label", `Hapus ${att.name}`);
      removeBtn.addEventListener("click", () => {
        setState((prev) => ({
          pendingAttachments: prev.pendingAttachments.filter((_item, i) => i !== idx),
        }));
      });

      chip.append(label, removeBtn);
      attachmentStrip.appendChild(chip);
    });
    syncControls();
  }

  async function ingestFiles(fileList) {
    const incoming = Array.from(fileList || []);
    if (incoming.length === 0) {
      return;
    }

    const added = [];
    for (const file of incoming) {
      if (getState().pendingAttachments.length + added.length >= MAX_FILES) {
        showToast(`Maksimal ${MAX_FILES} lampiran per pesan.`, "error");
        break;
      }
      const mime = (file.type || "").toLowerCase();
      try {
        if (ALLOWED_IMAGE_MIMES.has(mime)) {
          if (file.size > MAX_IMAGE_BYTES) {
            showToast(`Gambar "${file.name}" melebihi batas 5 MB.`, "error");
            continue;
          }
          const dataUrl = await readFileAsDataUrl(file);
          const commaIdx = dataUrl.indexOf(",");
          const base64 = commaIdx !== -1 ? dataUrl.slice(commaIdx + 1) : dataUrl;
          added.push({
            name: file.name,
            kind: "image",
            mime_type: mime,
            size_bytes: file.size,
            data_base64: base64,
            preview_data_url: dataUrl,
          });
        } else if (!mime.startsWith("image/")) {
          if (file.size > MAX_TEXT_BYTES) {
            showToast(`File teks "${file.name}" melebihi batas 512 KB.`, "error");
            continue;
          }
          const text = await readFileAsText(file);
          added.push({
            name: file.name,
            kind: "text",
            mime_type: mime || "text/plain",
            size_bytes: file.size,
            text_content: text,
          });
        } else {
          showToast(`Format gambar "${file.name}" tidak didukung (gunakan PNG/JPG/GIF/WEBP).`, "error");
        }
      } catch (err) {
        showToast(err.message || "Gagal memuat lampiran.", "error");
      }
    }

    if (added.length > 0) {
      setState((prev) => ({
        pendingAttachments: [...prev.pendingAttachments, ...added].slice(0, MAX_FILES),
      }));
    }
  }

  function triggerSend() {
    const state = getState();
    if (state.stream.active) {
      onStop();
      return;
    }
    const text = promptInput.value.trim();
    if (!text && state.pendingAttachments.length === 0) {
      return;
    }
    const attachments = state.pendingAttachments;
    promptInput.value = "";
    growWrap.dataset.replicatedValue = "";
    setState({ pendingAttachments: [] });
    onSend(text, attachments);
  }

  promptInput.addEventListener("input", syncGrow);
  promptInput.addEventListener("keydown", (ev) => {
    if (ev.key === "Enter" && !ev.shiftKey && !ev.isComposing) {
      ev.preventDefault();
      if (!getState().stream.active) {
        triggerSend();
      }
    }
  });
  promptInput.addEventListener("paste", (ev) => {
    const items = ev.clipboardData?.files;
    if (items && items.length > 0) {
      ev.preventDefault();
      ingestFiles(items);
    }
  });

  attachBtn.addEventListener("click", () => fileInput.click());
  fileInput.addEventListener("change", () => {
    ingestFiles(fileInput.files);
    fileInput.value = "";
  });

  composerBox.addEventListener("dragover", (ev) => {
    ev.preventDefault();
    composerBox.classList.add("is-dragover");
  });
  composerBox.addEventListener("dragleave", (ev) => {
    if (ev.relatedTarget && composerBox.contains(ev.relatedTarget)) {
      return;
    }
    composerBox.classList.remove("is-dragover");
  });
  composerBox.addEventListener("drop", (ev) => {
    ev.preventDefault();
    composerBox.classList.remove("is-dragover");
    if (ev.dataTransfer?.files?.length) {
      ingestFiles(ev.dataTransfer.files);
    }
  });

  thinkToggleBtn.addEventListener("click", onToggleThink);
  toolNotebookBtn.addEventListener("click", () => onToggleTool("notebook"));
  toolDbBtn.addEventListener("click", () => onToggleTool("database"));
  toolNetBtn.addEventListener("click", () => onToggleTool("internet"));
  toolLanBtn.addEventListener("click", () => onToggleTool("lan"));
  sendStopBtn.addEventListener("click", triggerSend);

  return {
    syncControls,
    renderAttachments,
    focus: () => promptInput.focus(),
  };
}
