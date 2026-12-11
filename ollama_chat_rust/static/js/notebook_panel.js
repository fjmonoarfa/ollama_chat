/** NotebookLM-style Sources Drawer: upload PDF/DOCX/text, toggle sources, preview chunks, delete. */

import {
  deleteNotebookSource,
  fetchNotebookSourceDetail,
  toggleNotebookSource,
  uploadNotebookSource,
} from "./api.js";
import { getState, setState } from "./state.js";
import { formatBytes, openConfirmDialog, showToast } from "./ui_helpers.js";

const MAX_DOC_BYTES = 10 * 1024 * 1024;

function readFileAsDataUrl(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ""));
    reader.onerror = () => reject(new Error(`Gagal membaca ${file.name}.`));
    reader.readAsDataURL(file);
  });
}

export function initNotebookPanel({ onSourcesChanged }) {
  const drawerBtn = document.getElementById("notebook-drawer-btn");
  const countBadge = document.getElementById("notebook-count-badge");
  const drawer = document.getElementById("notebook-drawer");
  const closeBtn = document.getElementById("close-notebook-btn");
  const dropzone = document.getElementById("notebook-dropzone");
  const fileInput = document.getElementById("notebook-file-input");
  const uploadBtn = document.getElementById("notebook-upload-btn");
  const listEl = document.getElementById("notebook-sources-list");
  const previewBox = document.getElementById("notebook-preview-box");
  const previewTitle = document.getElementById("notebook-preview-title");
  const previewContent = document.getElementById("notebook-preview-content");
  const closePreviewBtn = document.getElementById("close-notebook-preview-btn");

  drawerBtn.addEventListener("click", () => {
    drawer.hidden = !drawer.hidden;
    drawerBtn.classList.toggle("is-active", !drawer.hidden);
  });
  closeBtn.addEventListener("click", () => {
    drawer.hidden = true;
    drawerBtn.classList.remove("is-active");
  });
  closePreviewBtn.addEventListener("click", () => {
    previewBox.hidden = true;
  });

  uploadBtn.addEventListener("click", () => fileInput.click());
  fileInput.addEventListener("change", () => {
    handleFiles(fileInput.files);
    fileInput.value = "";
  });

  dropzone.addEventListener("dragover", (ev) => {
    ev.preventDefault();
    dropzone.classList.add("is-dragover");
  });
  dropzone.addEventListener("dragleave", () => dropzone.classList.remove("is-dragover"));
  dropzone.addEventListener("drop", (ev) => {
    ev.preventDefault();
    dropzone.classList.remove("is-dragover");
    if (ev.dataTransfer?.files?.length) {
      handleFiles(ev.dataTransfer.files);
    }
  });

  async function handleFiles(fileList) {
    for (const file of Array.from(fileList || [])) {
      if (file.size > MAX_DOC_BYTES) {
        showToast(`Dokumen "${file.name}" melebihi batas 10 MB.`, "error");
        continue;
      }
      uploadBtn.disabled = true;
      uploadBtn.textContent = "Memproses...";
      try {
        const dataUrl = await readFileAsDataUrl(file);
        const comma = dataUrl.indexOf(",");
        const base64 = comma !== -1 ? dataUrl.slice(comma + 1) : dataUrl;
        await uploadNotebookSource({
          filename: file.name,
          mime_type: file.type || "application/octet-stream",
          data_base64: base64,
        });
        await onSourcesChanged(true);
        showToast(`Sumber "${file.name}" berhasil diindeks ke Notebook.`, "success");
      } catch (err) {
        showToast(err.message || `Gagal memproses "${file.name}".`, "error");
      } finally {
        uploadBtn.disabled = false;
        uploadBtn.textContent = "+ Unggah Dokumen Sumber";
      }
    }
  }

  function render() {
    const sources = getState().notebookSources || [];
    const activeCount = sources.filter((s) => s.enabled).length;
    countBadge.hidden = activeCount === 0;
    countBadge.textContent = String(activeCount);

    listEl.textContent = "";
    if (sources.length === 0) {
      const empty = document.createElement("div");
      empty.className = "history-empty";
      empty.textContent = "Belum ada dokumen rujukan. Unggah PDF, DOCX, CSV, atau Markdown untuk mengaktifkan mode NotebookLM.";
      listEl.appendChild(empty);
      return;
    }

    for (const src of sources) {
      const card = document.createElement("div");
      card.className = "notebook-source-card";

      const top = document.createElement("div");
      top.className = "notebook-source-top";

      const checkbox = document.createElement("input");
      checkbox.type = "checkbox";
      checkbox.checked = src.enabled;
      checkbox.title = "Sertakan sumber ini sebagai rujukan percakapan";
      checkbox.addEventListener("change", async () => {
        try {
          await toggleNotebookSource(src.id, checkbox.checked);
          await onSourcesChanged(false);
        } catch (err) {
          checkbox.checked = !checkbox.checked;
          showToast(err.message, "error");
        }
      });

      const titleBtn = document.createElement("button");
      titleBtn.type = "button";
      titleBtn.className = "notebook-source-title";
      titleBtn.textContent = src.title;
      titleBtn.title = src.filename;
      titleBtn.addEventListener("click", async () => {
        try {
          const detail = await fetchNotebookSourceDetail(src.id);
          previewTitle.textContent = src.filename;
          previewContent.textContent = (detail.chunks || []).join("\n\n---\n\n");
          previewBox.hidden = false;
        } catch (err) {
          showToast(err.message, "error");
        }
      });

      const delBtn = document.createElement("button");
      delBtn.type = "button";
      delBtn.className = "pending-att-remove";
      delBtn.textContent = "×";
      delBtn.title = "Hapus sumber";
      delBtn.addEventListener("click", async () => {
        const ok = await openConfirmDialog({
          title: "Hapus Sumber Dokumen",
          message: `Hapus "${src.filename}" dari Notebook?`,
          confirmLabel: "Hapus",
          danger: true,
        });
        if (ok) {
          await deleteNotebookSource(src.id);
          if (previewTitle.textContent === src.filename) {
            previewBox.hidden = true;
          }
          await onSourcesChanged(false);
          showToast("Sumber dihapus.", "success");
        }
      });

      top.append(checkbox, titleBtn, delBtn);

      const meta = document.createElement("div");
      meta.className = "notebook-source-meta";
      meta.textContent = `${formatBytes(src.size_bytes)} · ${src.chunk_count} bagian · ${src.char_count.toLocaleString("id-ID")} karakter`;

      const prev = document.createElement("div");
      prev.className = "notebook-source-preview";
      prev.textContent = src.preview_text || "";

      card.append(top, meta, prev);
      listEl.appendChild(card);
    }
  }

  return {
    render,
    open: () => {
      drawer.hidden = false;
      drawerBtn.classList.add("is-active");
    },
  };
}
