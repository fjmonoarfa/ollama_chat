/** Gemini-style Model Selector dropdown showing TwIL reasoning models and all Ollama models. */

import { getSelectedModelInfo, getState } from "./state.js";
import { formatContextWindow } from "./ui_helpers.js";

export function initModelSelector({ onSelectModel, onRefreshModels }) {
  const pickerBtn = document.getElementById("model-picker-btn");
  const popover = document.getElementById("model-popover");
  const modelList = document.getElementById("model-list");
  const selectedLabel = document.getElementById("selected-model-label");
  const selectedBadge = document.getElementById("selected-model-badge");
  const refreshBtn = document.getElementById("refresh-models-btn");
  const heroSubtitle = document.getElementById("hero-model-subtitle");

  function setOpen(open) {
    popover.hidden = !open;
    pickerBtn.setAttribute("aria-expanded", String(open));
  }

  pickerBtn.addEventListener("click", (ev) => {
    ev.stopPropagation();
    setOpen(popover.hidden);
  });

  refreshBtn.addEventListener("click", async (ev) => {
    ev.stopPropagation();
    refreshBtn.disabled = true;
    try {
      await onRefreshModels();
    } finally {
      refreshBtn.disabled = false;
    }
  });

  document.addEventListener("click", (ev) => {
    if (!popover.hidden && !popover.contains(ev.target) && !pickerBtn.contains(ev.target)) {
      setOpen(false);
    }
  });

  document.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape" && !popover.hidden) {
      setOpen(false);
    }
  });

  function buildOption(model, isSelected) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.role = "option";
    btn.className = "model-option";
    if (isSelected) {
      btn.classList.add("is-selected");
      btn.setAttribute("aria-selected", "true");
    }

    const top = document.createElement("div");
    top.className = "model-option-top";

    const name = document.createElement("span");
    name.className = "model-option-name";
    name.textContent = model.display_name;
    top.appendChild(name);

    if (model.is_loaded) {
      const loaded = document.createElement("span");
      loaded.className = "pill-badge pill-loaded";
      loaded.textContent = "Aktif di GPU";
      top.appendChild(loaded);
    }

    const sub = document.createElement("div");
    sub.className = "model-option-sub";
    sub.textContent = model.subtitle;

    const meta = document.createElement("div");
    meta.className = "model-option-meta";

    if (model.supports_thinking) {
      const badge = document.createElement("span");
      badge.className = "pill-badge pill-thinking";
      badge.textContent = "Reasoning";
      meta.appendChild(badge);
    }

    const tags = [
      model.parameter_size !== "—" ? model.parameter_size : "",
      model.quantization_level !== "—" ? model.quantization_level : "",
      model.size_label !== "—" ? model.size_label : "",
      formatContextWindow(model.context_length),
    ].filter(Boolean);

    for (const label of tags) {
      const chip = document.createElement("span");
      chip.className = "pill-badge pill-neutral";
      chip.textContent = label;
      meta.appendChild(chip);
    }

    btn.append(top, sub, meta);
    btn.addEventListener("click", () => {
      onSelectModel(model.name);
      setOpen(false);
    });
    return btn;
  }

  function render() {
    const state = getState();
    const active = getSelectedModelInfo(state);

    if (active) {
      selectedLabel.textContent = active.display_name;
      selectedBadge.hidden = !active.supports_thinking;
      if (heroSubtitle) {
        heroSubtitle.textContent = `Menggunakan ${active.display_name} (${active.subtitle})`;
      }
    } else {
      selectedLabel.textContent = state.selectedModel.split("/").pop() || "Pilih Model";
      selectedBadge.hidden = true;
    }

    modelList.textContent = "";
    if (!state.models || state.models.length === 0) {
      const empty = document.createElement("div");
      empty.className = "history-empty";
      empty.textContent = "Daftar model belum tersedia. Pastikan Ollama aktif.";
      modelList.appendChild(empty);
      return;
    }

    const featured = state.models.filter((m) => m.featured);
    const others = state.models.filter((m) => !m.featured);

    if (featured.length > 0) {
      const lbl = document.createElement("div");
      lbl.className = "model-section-label";
      lbl.textContent = "Model Reasoning Unggulan (TwIL)";
      modelList.appendChild(lbl);
      for (const m of featured) {
        modelList.appendChild(buildOption(m, m.name === state.selectedModel));
      }
    }

    if (others.length > 0) {
      const lbl = document.createElement("div");
      lbl.className = "model-section-label";
      lbl.textContent = "Model Lainnya di Server Ollama";
      modelList.appendChild(lbl);
      for (const m of others) {
        modelList.appendChild(buildOption(m, m.name === state.selectedModel));
      }
    }
  }

  return { render };
}
