/** Shared UI helpers: toasts, modal dialogs, clipboard, and formatters. */

let activeDialogCleanup = null;

export function showToast(message, variant = "info") {
  const container = document.getElementById("toast-container");
  if (!container) {
    return;
  }
  const toast = document.createElement("div");
  toast.className = `toast toast-${variant}`;
  toast.textContent = message;
  container.appendChild(toast);

  window.setTimeout(() => {
    toast.remove();
  }, 3400);
}

export async function copyTextToClipboard(text) {
  try {
    if (navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch (_err) {
    // Fallback below
  }
  try {
    const area = document.createElement("textarea");
    area.value = text;
    area.setAttribute("readonly", "");
    area.className = "sr-copy-fallback";
    document.body.appendChild(area);
    area.select();
    const ok = document.execCommand("copy");
    area.remove();
    return ok;
  } catch (_err) {
    return false;
  }
}

export function formatBytes(bytes) {
  if (!bytes || bytes <= 0) {
    return "0 B";
  }
  if (bytes < 1024) {
    return `${bytes} B`;
  }
  if (bytes < 1024 * 1024) {
    return `${(bytes / 1024).toFixed(1)} KB`;
  }
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function formatContextWindow(tokens) {
  if (!tokens) {
    return "";
  }
  if (tokens >= 1024) {
    return `${Math.round(tokens / 1024)}K ctx`;
  }
  return `${tokens} ctx`;
}

export function formatDurationSeconds(ms) {
  if (!ms || ms <= 0) {
    return "0,1 dtk";
  }
  return `${(ms / 1000).toFixed(1).replace(".", ",")} dtk`;
}

export function isDialogOpen() {
  const el = document.getElementById("dialog-modal");
  return Boolean(el && !el.hidden);
}

export function openConfirmDialog({ title, message, confirmLabel = "Hapus", danger = false }) {
  if (activeDialogCleanup) {
    activeDialogCleanup(false);
  }
  return new Promise((resolve) => {
    const backdrop = document.getElementById("dialog-modal");
    const titleEl = document.getElementById("dialog-title");
    const msgEl = document.getElementById("dialog-message");
    const inputEl = document.getElementById("dialog-input");
    const cancelBtn = document.getElementById("dialog-cancel-btn");
    const confirmBtn = document.getElementById("dialog-confirm-btn");
    const prevFocus = document.activeElement;

    titleEl.textContent = title;
    msgEl.textContent = message;
    inputEl.hidden = true;
    confirmBtn.textContent = confirmLabel;
    confirmBtn.className = danger ? "btn-danger" : "btn-primary";
    backdrop.hidden = false;

    const cleanup = (result) => {
      activeDialogCleanup = null;
      backdrop.hidden = true;
      cancelBtn.removeEventListener("click", onCancel);
      confirmBtn.removeEventListener("click", onConfirm);
      backdrop.removeEventListener("click", onBackdrop);
      document.removeEventListener("keydown", onKey, true);
      if (prevFocus && typeof prevFocus.focus === "function") {
        prevFocus.focus();
      }
      resolve(result);
    };

    activeDialogCleanup = cleanup;
    const onCancel = () => cleanup(false);
    const onConfirm = () => cleanup(true);
    const onBackdrop = (ev) => {
      if (ev.target === backdrop) {
        cleanup(false);
      }
    };
    const onKey = (ev) => {
      if (ev.key === "Escape") {
        ev.stopPropagation();
        cleanup(false);
      }
    };

    cancelBtn.addEventListener("click", onCancel);
    confirmBtn.addEventListener("click", onConfirm);
    backdrop.addEventListener("click", onBackdrop);
    document.addEventListener("keydown", onKey, true);
    confirmBtn.focus();
  });
}

export function openPromptDialog({ title, message, initialValue = "", confirmLabel = "Simpan" }) {
  if (activeDialogCleanup) {
    activeDialogCleanup(null);
  }
  return new Promise((resolve) => {
    const backdrop = document.getElementById("dialog-modal");
    const titleEl = document.getElementById("dialog-title");
    const msgEl = document.getElementById("dialog-message");
    const inputEl = document.getElementById("dialog-input");
    const cancelBtn = document.getElementById("dialog-cancel-btn");
    const confirmBtn = document.getElementById("dialog-confirm-btn");
    const prevFocus = document.activeElement;

    titleEl.textContent = title;
    msgEl.textContent = message;
    inputEl.hidden = false;
    inputEl.value = initialValue;
    confirmBtn.textContent = confirmLabel;
    confirmBtn.className = "btn-primary";
    backdrop.hidden = false;

    const cleanup = (result) => {
      activeDialogCleanup = null;
      backdrop.hidden = true;
      cancelBtn.removeEventListener("click", onCancel);
      confirmBtn.removeEventListener("click", onConfirm);
      backdrop.removeEventListener("click", onBackdrop);
      inputEl.removeEventListener("keydown", onInputKey);
      document.removeEventListener("keydown", onDocKey, true);
      if (prevFocus && typeof prevFocus.focus === "function") {
        prevFocus.focus();
      }
      resolve(result);
    };

    activeDialogCleanup = cleanup;
    const onCancel = () => cleanup(null);
    const onConfirm = () => {
      const val = inputEl.value.trim();
      cleanup(val || null);
    };
    const onBackdrop = (ev) => {
      if (ev.target === backdrop) {
        cleanup(null);
      }
    };
    const onInputKey = (ev) => {
      if (ev.key === "Enter") {
        ev.preventDefault();
        onConfirm();
      }
    };
    const onDocKey = (ev) => {
      if (ev.key === "Escape") {
        ev.stopPropagation();
        cleanup(null);
      }
    };

    cancelBtn.addEventListener("click", onCancel);
    confirmBtn.addEventListener("click", onConfirm);
    backdrop.addEventListener("click", onBackdrop);
    inputEl.addEventListener("keydown", onInputKey);
    document.addEventListener("keydown", onDocKey, true);
    inputEl.focus();
    inputEl.select();
  });
}
