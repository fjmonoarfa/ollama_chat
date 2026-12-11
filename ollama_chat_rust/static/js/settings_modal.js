/** Tabbed Settings Modal: Model/Ollama, MySQL & PostgreSQL Connectors (Option A/B), Account & Admin Users. */

import {
  adminCreateUser,
  adminDeleteUser,
  adminUpdateUser,
  changeOwnPassword,
  createDbConnection,
  deleteDbConnection,
  testDbConnection,
  updateDbConnection,
} from "./api.js";
import { getState } from "./state.js";
import { isDialogOpen, openConfirmDialog, openPromptDialog, showToast } from "./ui_helpers.js";

const SYSTEM_PRESETS = {
  default:
    "Anda adalah asisten AI yang cerdas, akurat, dan ramah. Jawab pertanyaan dengan jelas, terstruktur, dan gunakan Markdown bila membantu.",
  coding:
    "Anda adalah senior software engineer. Berikan solusi kode yang bersih, aman, modular, teruji, beserta penjelasan singkat tanpa bertele-tele.",
  reasoning:
    "Pikirkan setiap masalah secara sistematis, verifikasi asumsi langkah demi langkah, tunjukkan logika dengan jelas, lalu berikan kesimpulan akhir yang tegas.",
  concise:
    "Jawab secara langsung, ringkas, dan padat dalam Bahasa Indonesia. Gunakan poin-poin atau tabel jika memudahkan pembacaan.",
};

export function initSettingsModal(callbacks) {
  const modal = document.getElementById("settings-modal");
  const closeBtn = document.getElementById("close-settings-btn");
  const cancelBtn = document.getElementById("cancel-settings-btn");
  const saveBtn = document.getElementById("save-settings-btn");
  const resetBtn = document.getElementById("reset-settings-btn");
  const clearHistoryBtn = document.getElementById("clear-history-btn");
  const testConnBtn = document.getElementById("test-connection-btn");
  const presetsWrap = document.getElementById("system-presets");

  const tabBtns = Array.from(modal.querySelectorAll(".modal-tab-btn[data-tab]"));
  const tabPanels = Array.from(modal.querySelectorAll(".tab-panel[data-tab-panel]"));

  const connVal = document.getElementById("settings-conn-val");
  const verVal = document.getElementById("settings-ver-val");
  const runningVal = document.getElementById("settings-running-val");

  const systemPromptInput = document.getElementById("setting-system-prompt");
  const defaultModelSelect = document.getElementById("setting-default-model");
  const numCtxSelect = document.getElementById("setting-num-ctx");
  const tempRange = document.getElementById("setting-temperature");
  const topPRange = document.getElementById("setting-top-p");
  const topKRange = document.getElementById("setting-top-k");
  const repeatRange = document.getElementById("setting-repeat-penalty");
  const thinkCheckbox = document.getElementById("setting-think-default");

  const valNumCtx = document.getElementById("val-num-ctx");
  const valTemp = document.getElementById("val-temperature");
  const valTopP = document.getElementById("val-top-p");
  const valTopK = document.getElementById("val-top-k");
  const valRepeat = document.getElementById("val-repeat-penalty");

  // DB Connector Form
  const dbForm = document.getElementById("db-conn-form");
  const dbDriverSelect = document.getElementById("db-driver");
  const dbPortInput = document.getElementById("db-port");
  const dbListEl = document.getElementById("db-conn-list");

  // Account & Admin Forms
  const changePwForm = document.getElementById("change-pw-form");
  const adminSection = document.getElementById("admin-users-section");
  const adminCreateForm = document.getElementById("admin-create-user-form");
  const adminUsersList = document.getElementById("admin-users-list");

  function switchTab(tabName) {
    for (const btn of tabBtns) {
      btn.classList.toggle("is-active", btn.dataset.tab === tabName);
    }
    for (const panel of tabPanels) {
      panel.hidden = panel.dataset.tabPanel !== tabName;
    }
    saveBtn.hidden = tabName !== "model";
  }

  for (const btn of tabBtns) {
    btn.addEventListener("click", () => switchTab(btn.dataset.tab));
  }

  dbDriverSelect.addEventListener("change", () => {
    dbPortInput.value = dbDriverSelect.value === "mysql" ? "3306" : "5432";
  });

  function syncReadouts() {
    valNumCtx.textContent = numCtxSelect.value;
    valTemp.textContent = Number(tempRange.value).toFixed(2);
    valTopP.textContent = Number(topPRange.value).toFixed(2);
    valTopK.textContent = topKRange.value;
    valRepeat.textContent = Number(repeatRange.value).toFixed(2);
  }

  for (const el of [numCtxSelect, tempRange, topPRange, topKRange, repeatRange]) {
    el.addEventListener("input", syncReadouts);
  }

  presetsWrap.addEventListener("click", (ev) => {
    const btn = ev.target.closest("button[data-preset]");
    if (btn && SYSTEM_PRESETS[btn.dataset.preset]) {
      systemPromptInput.value = SYSTEM_PRESETS[btn.dataset.preset];
    }
  });

  function ensureOption(selectEl, value, label) {
    if (!value) {
      return;
    }
    const exists = Array.from(selectEl.options).some((opt) => opt.value === String(value));
    if (!exists) {
      const opt = document.createElement("option");
      opt.value = String(value);
      opt.textContent = label || String(value);
      selectEl.appendChild(opt);
    }
  }

  function populateModelForm() {
    const state = getState();
    const s = state.settings;
    defaultModelSelect.textContent = "";
    const models = state.models.length > 0 ? state.models : [{ name: state.selectedModel, display_name: state.selectedModel }];
    for (const m of models) {
      ensureOption(defaultModelSelect, m.name, `${m.display_name} (${m.name})`);
    }
    if (s) {
      systemPromptInput.value = s.system_prompt || "";
      ensureOption(defaultModelSelect, s.default_model, s.default_model);
      defaultModelSelect.value = s.default_model || state.selectedModel;
      ensureOption(numCtxSelect, s.num_ctx, `${s.num_ctx} token`);
      numCtxSelect.value = String(s.num_ctx || 8192);
      tempRange.value = String(s.temperature ?? 0.7);
      topPRange.value = String(s.top_p ?? 0.9);
      topKRange.value = String(s.top_k ?? 40);
      repeatRange.value = String(s.repeat_penalty ?? 1.1);
      thinkCheckbox.checked = Boolean(s.think_default);
    }
    syncReadouts();
    renderHealthDetails(state.health);
  }

  function renderDbConnections() {
    const list = getState().dbConnections || [];
    dbListEl.textContent = "";
    if (list.length === 0) {
      const empty = document.createElement("div");
      empty.className = "history-empty";
      empty.textContent = "Belum ada koneksi MySQL atau PostgreSQL.";
      dbListEl.appendChild(empty);
      return;
    }

    for (const conn of list) {
      const card = document.createElement("div");
      card.className = "db-conn-card";

      const head = document.createElement("div");
      head.className = "db-conn-head";

      const info = document.createElement("div");
      const title = document.createElement("strong");
      title.textContent = `${conn.name} (${conn.driver.toUpperCase()})`;
      const sub = document.createElement("div");
      sub.className = "popover-subtitle";
      sub.textContent = `${conn.username}@${conn.host}:${conn.port}/${conn.database_name}`;
      info.append(title, sub);

      const actions = document.createElement("div");
      actions.className = "db-conn-actions";

      const modeSelect = document.createElement("select");
      modeSelect.className = "mode-select-sm";
      modeSelect.title = "Kebijakan Akses Database";
      const optA = new Option("Opsi A: Read-Only", "read_only");
      const optB = new Option("Opsi B: Read & Write", "read_write");
      modeSelect.append(optA, optB);
      modeSelect.value = conn.access_mode;
      modeSelect.addEventListener("change", async () => {
        try {
          await updateDbConnection(conn.id, { access_mode: modeSelect.value });
          await callbacks.onRefreshDbConnections();
          showToast(`Mode akses "${conn.name}" diubah.`, "success");
        } catch (err) {
          showToast(err.message, "error");
        }
      });

      const toggleBtn = document.createElement("button");
      toggleBtn.type = "button";
      toggleBtn.className = "btn-secondary btn-sm";
      toggleBtn.textContent = conn.enabled ? "Aktif" : "Nonaktif";
      toggleBtn.addEventListener("click", async () => {
        await updateDbConnection(conn.id, { enabled: !conn.enabled });
        await callbacks.onRefreshDbConnections();
      });

      const testBtn = document.createElement("button");
      testBtn.type = "button";
      testBtn.className = "btn-secondary btn-sm";
      testBtn.textContent = "Uji";
      testBtn.addEventListener("click", async () => {
        testBtn.disabled = true;
        try {
          const res = await testDbConnection(conn.id);
          showToast(res.message, res.connected ? "success" : "error");
        } catch (err) {
          showToast(err.message, "error");
        } finally {
          testBtn.disabled = false;
        }
      });

      const delBtn = document.createElement("button");
      delBtn.type = "button";
      delBtn.className = "btn-danger btn-sm";
      delBtn.textContent = "Hapus";
      delBtn.addEventListener("click", async () => {
        const ok = await openConfirmDialog({
          title: "Hapus Koneksi Database",
          message: `Hapus koneksi "${conn.name}"?`,
          confirmLabel: "Hapus",
          danger: true,
        });
        if (ok) {
          await deleteDbConnection(conn.id);
          await callbacks.onRefreshDbConnections();
        }
      });

      actions.append(modeSelect, toggleBtn, testBtn, delBtn);
      head.append(info, actions);
      card.appendChild(head);
      dbListEl.appendChild(card);
    }
  }

  function renderAdminUsers() {
    const state = getState();
    const isAdmin = state.user?.role === "admin";
    adminSection.hidden = !isAdmin;
    if (!isAdmin) {
      return;
    }
    const users = state.adminUsers || [];
    adminUsersList.textContent = "";

    for (const u of users) {
      const card = document.createElement("div");
      card.className = "db-conn-card";
      const head = document.createElement("div");
      head.className = "db-conn-head";

      const info = document.createElement("div");
      const title = document.createElement("strong");
      title.textContent = `${u.username} (${u.display_name})`;
      const sub = document.createElement("div");
      sub.className = "popover-subtitle";
      sub.textContent = `${u.role} · ${u.auth_provider} · ${u.is_active ? "Aktif" : "Nonaktif"}`;
      info.append(title, sub);

      const actions = document.createElement("div");
      actions.className = "db-conn-actions";

      if (u.auth_provider === "local") {
        const resetPwBtn = document.createElement("button");
        resetPwBtn.type = "button";
        resetPwBtn.className = "btn-secondary btn-sm";
        resetPwBtn.textContent = "Reset PW";
        resetPwBtn.addEventListener("click", async () => {
          const nextPw = await openPromptDialog({
            title: `Reset Password (${u.username})`,
            message: "Masukkan password baru (minimal 6 karakter):",
            confirmLabel: "Simpan",
          });
          if (nextPw) {
            try {
              await adminUpdateUser(u.id, { password: nextPw });
              showToast(`Password "${u.username}" diperbarui.`, "success");
            } catch (err) {
              showToast(err.message, "error");
            }
          }
        });
        actions.appendChild(resetPwBtn);
      }

      if (u.id !== state.user.id) {
        const toggleBtn = document.createElement("button");
        toggleBtn.type = "button";
        toggleBtn.className = "btn-secondary btn-sm";
        toggleBtn.textContent = u.is_active ? "Nonaktifkan" : "Aktifkan";
        toggleBtn.addEventListener("click", async () => {
          await adminUpdateUser(u.id, { is_active: !u.is_active });
          await callbacks.onRefreshAdminUsers();
        });

        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "btn-danger btn-sm";
        delBtn.textContent = "Hapus";
        delBtn.addEventListener("click", async () => {
          const ok = await openConfirmDialog({
            title: "Hapus Pengguna",
            message: `Hapus user "${u.username}" dan seluruh riwayatnya?`,
            confirmLabel: "Hapus",
            danger: true,
          });
          if (ok) {
            await adminDeleteUser(u.id);
            await callbacks.onRefreshAdminUsers();
          }
        });
        actions.append(toggleBtn, delBtn);
      }

      head.append(info, actions);
      card.appendChild(head);
      adminUsersList.appendChild(card);
    }
  }

  dbForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    try {
      await createDbConnection({
        name: document.getElementById("db-name").value.trim(),
        driver: dbDriverSelect.value,
        host: document.getElementById("db-host").value.trim(),
        port: Number(dbPortInput.value),
        database_name: document.getElementById("db-dbname").value.trim(),
        username: document.getElementById("db-username").value.trim(),
        password: document.getElementById("db-password").value,
        access_mode: document.getElementById("db-access-mode").value,
      });
      dbForm.reset();
      dbPortInput.value = dbDriverSelect.value === "mysql" ? "3306" : "5432";
      await callbacks.onRefreshDbConnections();
      showToast("Koneksi database berhasil disimpan.", "success");
    } catch (err) {
      showToast(err.message, "error");
    }
  });

  changePwForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    const cur = document.getElementById("pw-current").value;
    const next = document.getElementById("pw-new").value;
    try {
      await changeOwnPassword(cur, next);
      changePwForm.reset();
      showToast("Password berhasil diperbarui.", "success");
    } catch (err) {
      showToast(err.message, "error");
    }
  });

  adminCreateForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    try {
      await adminCreateUser({
        username: document.getElementById("new-user-username").value.trim(),
        display_name: document.getElementById("new-user-display").value.trim(),
        password: document.getElementById("new-user-password").value,
        role: document.getElementById("new-user-role").value,
      });
      adminCreateForm.reset();
      await callbacks.onRefreshAdminUsers();
      showToast("User lokal berhasil ditambahkan.", "success");
    } catch (err) {
      showToast(err.message, "error");
    }
  });

  function renderHealthDetails(health) {
    if (!health) {
      connVal.textContent = "Memeriksa...";
      verVal.textContent = "—";
      runningVal.textContent = "—";
      return;
    }
    connVal.textContent = health.connected ? "Terhubung" : "Terputus";
    verVal.textContent = health.connected
      ? `v${health.version || "?"} (${health.latency_ms ?? 0} ms)`
      : health.error || "Tidak terjangkau";
    runningVal.textContent =
      health.running_models && health.running_models.length > 0
        ? health.running_models.join(", ")
        : "Belum ada model termuat di VRAM";
  }

  function close() {
    modal.hidden = true;
  }

  function open(initialTab = "model") {
    switchTab(initialTab);
    populateModelForm();
    renderDbConnections();
    renderAdminUsers();
    modal.hidden = false;
    callbacks.onTestConnection();
    callbacks.onRefreshDbConnections();
    if (getState().user?.role === "admin") {
      callbacks.onRefreshAdminUsers();
    }
  }

  closeBtn.addEventListener("click", close);
  cancelBtn.addEventListener("click", close);
  modal.addEventListener("click", (ev) => {
    if (ev.target === modal) {
      close();
    }
  });
  document.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape" && !modal.hidden && !isDialogOpen()) {
      close();
    }
  });

  testConnBtn.addEventListener("click", async () => {
    testConnBtn.disabled = true;
    try {
      await callbacks.onTestConnection();
    } finally {
      testConnBtn.disabled = false;
    }
  });

  saveBtn.addEventListener("click", async () => {
    saveBtn.disabled = true;
    try {
      const ok = await callbacks.onSaveSettings({
        default_model: defaultModelSelect.value,
        system_prompt: systemPromptInput.value,
        num_ctx: Number(numCtxSelect.value),
        temperature: Number(tempRange.value),
        top_p: Number(topPRange.value),
        top_k: Number(topKRange.value),
        repeat_penalty: Number(repeatRange.value),
        think_default: thinkCheckbox.checked,
      });
      if (ok) {
        close();
      }
    } finally {
      saveBtn.disabled = false;
    }
  });

  resetBtn.addEventListener("click", async () => {
    resetBtn.disabled = true;
    try {
      await callbacks.onResetSettings();
      populateModelForm();
    } finally {
      resetBtn.disabled = false;
    }
  });

  clearHistoryBtn.addEventListener("click", async () => {
    const confirmed = await openConfirmDialog({
      title: "Hapus Semua Riwayat",
      message: "Seluruh riwayat percakapan Anda akan dihapus permanen. Lanjutkan?",
      confirmLabel: "Hapus Semua",
      danger: true,
    });
    if (confirmed) {
      const ok = await callbacks.onClearAllHistory();
      if (ok) {
        close();
      }
    }
  });

  return { open, close, renderHealthDetails, renderDbConnections, renderAdminUsers };
}
