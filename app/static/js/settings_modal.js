/** Settings modal: Ollama health probe, system prompt presets, sliders, reset, and clear history. */

import { getState } from "./state.js";
import { openConfirmDialog } from "./ui_helpers.js";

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
    if (!btn) {
      return;
    }
    const text = SYSTEM_PRESETS[btn.dataset.preset];
    if (text) {
      systemPromptInput.value = text;
    }
  });

  function populateForm() {
    const state = getState();
    const s = state.settings;

    defaultModelSelect.textContent = "";
    const models = state.models.length > 0
      ? state.models
      : [{ name: state.selectedModel, display_name: state.selectedModel }];

    for (const m of models) {
      const opt = document.createElement("option");
      opt.value = m.name;
      opt.textContent = `${m.display_name} (${m.name})`;
      defaultModelSelect.appendChild(opt);
    }

    if (s) {
      systemPromptInput.value = s.system_prompt || "";
      defaultModelSelect.value = s.default_model || state.selectedModel;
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

  function open() {
    populateForm();
    modal.hidden = false;
    callbacks.onTestConnection();
  }

  closeBtn.addEventListener("click", close);
  cancelBtn.addEventListener("click", close);
  modal.addEventListener("click", (ev) => {
    if (ev.target === modal) {
      close();
    }
  });
  document.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape" && !modal.hidden) {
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
      await callbacks.onSaveSettings({
        default_model: defaultModelSelect.value,
        system_prompt: systemPromptInput.value,
        num_ctx: Number(numCtxSelect.value),
        temperature: Number(tempRange.value),
        top_p: Number(topPRange.value),
        top_k: Number(topKRange.value),
        repeat_penalty: Number(repeatRange.value),
        think_default: thinkCheckbox.checked,
      });
      close();
    } finally {
      saveBtn.disabled = false;
    }
  });

  resetBtn.addEventListener("click", async () => {
    await callbacks.onResetSettings();
    populateForm();
  });

  clearHistoryBtn.addEventListener("click", async () => {
    const confirmed = await openConfirmDialog({
      title: "Hapus Semua Riwayat",
      message: "Seluruh riwayat percakapan di database lokal akan dihapus permanen. Lanjutkan?",
      confirmLabel: "Hapus Semua",
      danger: true,
    });
    if (confirmed) {
      await callbacks.onClearAllHistory();
      close();
    }
  });

  return { open, close, renderHealthDetails };
}
