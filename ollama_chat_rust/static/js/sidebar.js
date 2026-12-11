/** Collapsible Gemini sidebar: grouped history, search, and item context menu. */

import { downloadConversationExport } from "./api.js";
import { getState } from "./state.js";
import { groupConversationsByDate } from "./tree.js";
import { isDialogOpen, openConfirmDialog, openPromptDialog, showToast } from "./ui_helpers.js";

const SIDEBAR_STORAGE_KEY = "ollama_gemini_sidebar_collapsed";

export function initSidebar(callbacks) {
  const shell = document.getElementById("app-shell");
  const backdrop = document.getElementById("sidebar-backdrop");
  const toggleBtn = document.getElementById("sidebar-toggle-btn");
  const mobileMenuBtn = document.getElementById("mobile-menu-btn");
  const searchFocusBtn = document.getElementById("sidebar-search-focus-btn");
  const newChatBtn = document.getElementById("new-chat-btn");
  const searchInput = document.getElementById("history-search-input");
  const historyList = document.getElementById("history-list");
  const contextMenu = document.getElementById("chat-context-menu");
  const healthBtn = document.getElementById("health-status-btn");
  const settingsBtn = document.getElementById("open-settings-btn");

  let menuTargetConv = null;
  let searchTimer = null;

  try {
    if (localStorage.getItem(SIDEBAR_STORAGE_KEY) === "1" && window.innerWidth > 860) {
      shell.classList.add("sidebar-collapsed");
      toggleBtn.setAttribute("aria-expanded", "false");
    }
  } catch (_err) {
    // Ignore storage error
  }

  function closeMobileDrawer() {
    shell.classList.remove("mobile-drawer-open");
    backdrop.hidden = true;
  }

  function closeContextMenu() {
    contextMenu.hidden = true;
    menuTargetConv = null;
  }

  toggleBtn.addEventListener("click", () => {
    if (window.innerWidth <= 860) {
      closeMobileDrawer();
      return;
    }
    const collapsed = shell.classList.toggle("sidebar-collapsed");
    toggleBtn.setAttribute("aria-expanded", String(!collapsed));
    try {
      localStorage.setItem(SIDEBAR_STORAGE_KEY, collapsed ? "1" : "0");
    } catch (_err) {
      // Ignore storage error
    }
  });

  mobileMenuBtn.addEventListener("click", () => {
    shell.classList.add("mobile-drawer-open");
    backdrop.hidden = false;
  });

  backdrop.addEventListener("click", closeMobileDrawer);
  searchFocusBtn.addEventListener("click", () => searchInput.focus());
  newChatBtn.addEventListener("click", () => {
    closeMobileDrawer();
    callbacks.onNewChat();
  });
  healthBtn.addEventListener("click", () => {
    closeMobileDrawer();
    callbacks.onOpenSettings();
  });
  settingsBtn.addEventListener("click", () => {
    closeMobileDrawer();
    callbacks.onOpenSettings();
  });

  searchInput.addEventListener("input", () => {
    window.clearTimeout(searchTimer);
    searchTimer = window.setTimeout(() => {
      callbacks.onSearch(searchInput.value);
    }, 240);
  });

  document.addEventListener("click", (ev) => {
    if (!contextMenu.hidden && !contextMenu.contains(ev.target)) {
      closeContextMenu();
    }
  });

  document.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape" && !isDialogOpen()) {
      closeContextMenu();
      closeMobileDrawer();
    }
  });

  contextMenu.addEventListener("click", async (ev) => {
    const btn = ev.target.closest("button[data-action]");
    if (!btn || !menuTargetConv) {
      return;
    }
    const conv = menuTargetConv;
    const action = btn.dataset.action;
    closeContextMenu();

    if (action === "pin") {
      await callbacks.onTogglePin(conv);
    } else if (action === "rename") {
      const nextTitle = await openPromptDialog({
        title: "Ganti Nama Obrolan",
        message: "Masukkan judul baru untuk obrolan ini:",
        initialValue: conv.title,
        confirmLabel: "Simpan",
      });
      if (nextTitle && nextTitle !== conv.title) {
        await callbacks.onRename(conv.id, nextTitle);
      }
    } else if (action === "export-md" || action === "export-json") {
      try {
        await downloadConversationExport(conv.id, action === "export-md" ? "md" : "json", conv.title);
      } catch (err) {
        showToast(err.message || "Gagal mengekspor obrolan.", "error");
      }
    } else if (action === "delete") {
      const ok = await openConfirmDialog({
        title: "Hapus Obrolan",
        message: `Yakin ingin menghapus "${conv.title}"? Riwayat pesan di dalamnya akan hilang permanen.`,
        confirmLabel: "Hapus",
        danger: true,
      });
      if (ok) {
        await callbacks.onDelete(conv.id);
      }
    }
  });

  function openMenuFor(conv, anchorEl) {
    menuTargetConv = conv;
    const pinBtn = contextMenu.querySelector('[data-action="pin"]');
    if (pinBtn) {
      pinBtn.textContent = conv.pinned ? "Lepas sematan" : "Sematkan";
    }
    contextMenu.hidden = false;
    const rect = anchorEl.getBoundingClientRect();
    const menuRect = contextMenu.getBoundingClientRect();
    const left = Math.min(rect.right + 4, window.innerWidth - menuRect.width - 12);
    const top = Math.min(rect.top, window.innerHeight - menuRect.height - 12);
    contextMenu.style.left = `${Math.max(12, left)}px`;
    contextMenu.style.top = `${Math.max(12, top)}px`;
  }

  function render() {
    closeContextMenu();
    const state = getState();
    if (document.activeElement !== searchInput && searchInput.value !== state.searchQuery) {
      searchInput.value = state.searchQuery;
    }

    const groups = groupConversationsByDate(state.conversations);
    historyList.textContent = "";

    if (groups.length === 0) {
      const empty = document.createElement("div");
      empty.className = "history-empty";
      empty.textContent = state.searchQuery.trim()
        ? "Tidak ada obrolan yang cocok."
        : "Belum ada riwayat obrolan.";
      historyList.appendChild(empty);
      return;
    }

    for (const group of groups) {
      const section = document.createElement("div");
      section.className = "history-group";

      const heading = document.createElement("div");
      heading.className = "history-group-label";
      heading.textContent = group.label;
      section.appendChild(heading);

      for (const conv of group.items) {
        const row = document.createElement("div");
        row.className = "history-item";
        if (conv.id === state.activeConversationId && !state.temporaryMode) {
          row.classList.add("is-active");
        }

        const mainBtn = document.createElement("button");
        mainBtn.type = "button";
        mainBtn.className = "history-item-main";
        mainBtn.title = conv.title;
        mainBtn.addEventListener("click", () => {
          closeMobileDrawer();
          callbacks.onSelectConversation(conv.id);
        });

        if (conv.pinned) {
          const pin = document.createElement("span");
          pin.className = "history-pin-icon";
          pin.textContent = "★";
          pin.setAttribute("aria-label", "Disematkan");
          mainBtn.appendChild(pin);
        }

        const titleSpan = document.createElement("span");
        titleSpan.className = "history-item-title";
        titleSpan.textContent = conv.title;
        mainBtn.appendChild(titleSpan);

        const menuBtn = document.createElement("button");
        menuBtn.type = "button";
        menuBtn.className = "history-menu-btn";
        menuBtn.title = "Opsi obrolan";
        menuBtn.setAttribute("aria-label", `Opsi untuk ${conv.title}`);
        menuBtn.textContent = "⋮";
        menuBtn.addEventListener("click", (ev) => {
          ev.stopPropagation();
          openMenuFor(conv, menuBtn);
        });

        row.append(mainBtn, menuBtn);
        section.appendChild(row);
      }
      historyList.appendChild(section);
    }
  }

  function renderHealth(health) {
    const dot = document.getElementById("health-dot");
    const label = document.getElementById("health-label");
    if (!dot || !label) {
      return;
    }
    dot.className = "status-dot";
    if (!health) {
      dot.classList.add("status-checking");
      label.textContent = "Memeriksa Ollama...";
      return;
    }
    if (health.connected) {
      dot.classList.add("status-online");
      const latency = health.latency_ms !== null ? ` · ${health.latency_ms} ms` : "";
      label.textContent = `Ollama Terhubung${latency}`;
    } else {
      dot.classList.add("status-offline");
      label.textContent = "Ollama Terputus";
    }
  }

  return {
    render,
    renderHealth,
    focusSearch: () => {
      shell.classList.remove("sidebar-collapsed");
      searchInput.focus();
      searchInput.select();
    },
  };
}
