/** Floating Gemini pill composer: auto-grow textarea, file/image upload, Thinking pill, Send/Stop. */

import { getSelectedModelInfo, getState, setState } from "./state.js";
import { formatBytes, showToast } from "./ui_helpers.js";

const MAX_FILES = 5;
const MAX_TEXT_BYTES = 512 * 1024;
const MAX_IMAGE_BYTES = 5 * 1024 * 1024;
const IMAGE_MIME_PREFIX = "image/";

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

export function initComposer({ onSend, onStop, onToggleThink }) {
  const composerBox = document.getElementById("composer-box");
  const growWrap = document.getElementById("textarea-grow-wrap");
  const promptInput = document.getElementById("prompt-input");
  const fileInput = document.getElementById("file-input");
  const attachBtn = document.getElementById("attach-btn");
  const attachmentStrip = document.getElementById("attachment-strip");
  const visionWarning = document.getElementById("vision-warning-banner");
  const thinkToggleBtn = document.getElementById("think-toggle-btn");
  const sendStopBtn = document.getElementById("send-stop-btn");

  function syncGrow() {
    growWrap.dataset.replicatedValue = promptInput.value;
    syncControls();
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
    thinkToggleBtn.classList.toggle("is-active", Boolean(state.thinkEnabled));
    thinkToggleBtn.setAttribute("aria-pressed", String(Boolean(state.thinkEnabled)));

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

    const current = getState().pendingAttachments;
    const next = [...current];

    for (const file of incoming) {
      if (next.length >= MAX_FILES) {
        showToast(`Maksimal ${MAX_FILES} lampiran per pesan.`, "error");
        break;
      }

      const isImage = (file.type || "").startsWith(IMAGE_MIME_PREFIX);
      try {
        if (isImage) {
          if (file.size > MAX_IMAGE_BYTES) {
            showToast(`Gambar "${file.name}" melebihi batas 5 MB.`, "error");
            continue;
          }
          const dataUrl = await readFileAsDataUrl(file);
          const base64 = dataUrl.includes(",") ? dataUrl.split(",", 2)[1] : dataUrl;
          next.push({
            name: file.name,
            kind: "image",
            mime_type: file.type || "image/png",
            size_bytes: file.size,
            data_base64: base64,
            preview_data_url: dataUrl,
          });
        } else {
          if (file.size > MAX_TEXT_BYTES) {
            showToast(`File teks "${file.name}" melebihi batas 512 KB.`, "error");
            continue;
          }
          const text = await readFileAsText(file);
          next.push({
            name: file.name,
            kind: "text",
            mime_type: file.type || "text/plain",
            size_bytes: file.size,
            text_content: text,
          });
        }
      } catch (err) {
        showToast(err.message || "Gagal memuat lampiran.", "error");
      }
    }

    setState({ pendingAttachments: next });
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
  composerBox.addEventListener("dragleave", () => {
    composerBox.classList.remove("is-dragover");
  });
  composerBox.addEventListener("drop", (ev) => {
    ev.preventDefault();
    composerBox.classList.remove("is-dragover");
    if (ev.dataTransfer?.files?.length) {
      ingestFiles(ev.dataTransfer.files);
    }
  });

  thinkToggleBtn.addEventListener("click", () => onToggleThink());
  sendStopBtn.addEventListener("click", triggerSend);

  return {
    syncControls,
    renderAttachments,
    focus: () => promptInput.focus(),
  };
}
