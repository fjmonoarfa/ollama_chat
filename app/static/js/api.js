/** CSRF-aware API client and POST ReadableStream SSE frame parser. */

function getCsrfToken() {
  return document.querySelector('meta[name="csrf-token"]')?.getAttribute("content") || "";
}

async function requestJson(url, options = {}) {
  const method = (options.method || "GET").toUpperCase();
  const headers = {
    Accept: "application/json",
    ...(options.headers || {}),
  };

  if (method !== "GET" && method !== "HEAD") {
    headers["X-CSRF-Token"] = getCsrfToken();
    if (options.body !== undefined) {
      headers["Content-Type"] = "application/json";
    }
  }

  const response = await fetch(url, {
    ...options,
    method,
    headers,
    credentials: "same-origin",
  });

  let payload = null;
  try {
    payload = await response.json();
  } catch (_err) {
    payload = null;
  }

  if (!response.ok || (payload && payload.success === false)) {
    const msg = payload?.error || `Permintaan gagal (HTTP ${response.status}).`;
    const error = new Error(msg);
    error.status = response.status;
    error.code = payload?.code || "HTTP_ERROR";
    throw error;
  }

  return payload?.data ?? payload;
}

export function fetchHealth() {
  return requestJson("/api/health");
}

export function fetchModels(forceRefresh = false) {
  const suffix = forceRefresh ? "?refresh=1" : "";
  return requestJson(`/api/models${suffix}`);
}

export function fetchConversations(query = "") {
  const trimmed = query.trim();
  const suffix = trimmed ? `?q=${encodeURIComponent(trimmed)}` : "";
  return requestJson(`/api/conversations${suffix}`);
}

export function fetchConversationDetail(conversationId) {
  return requestJson(`/api/conversations/${encodeURIComponent(conversationId)}`);
}

export function updateConversation(conversationId, patch) {
  return requestJson(`/api/conversations/${encodeURIComponent(conversationId)}`, {
    method: "PATCH",
    body: JSON.stringify(patch),
  });
}

export function deleteConversation(conversationId) {
  return requestJson(`/api/conversations/${encodeURIComponent(conversationId)}`, {
    method: "DELETE",
  });
}

export function clearAllConversations() {
  return requestJson("/api/conversations", { method: "DELETE" });
}

export function fetchSettings() {
  return requestJson("/api/settings");
}

export function saveSettings(patch) {
  return requestJson("/api/settings", {
    method: "PATCH",
    body: JSON.stringify(patch),
  });
}

export function resetSettings() {
  return requestJson("/api/settings/reset", {
    method: "POST",
    body: JSON.stringify({}),
  });
}

export function stopStreamOnServer(streamId) {
  if (!streamId) {
    return Promise.resolve({ cancelled: false });
  }
  return requestJson("/api/chat/stop", {
    method: "POST",
    body: JSON.stringify({ stream_id: streamId }),
  }).catch(() => ({ cancelled: false }));
}

export function getExportUrl(conversationId, format) {
  return `/api/conversations/${encodeURIComponent(conversationId)}/export?format=${encodeURIComponent(format)}`;
}

/**
 * Execute a POST SSE request and invoke onEvent({ event, data }) for every frame.
 */
export async function consumeSseStream(url, payload, { signal, onEvent }) {
  const response = await fetch(url, {
    method: "POST",
    credentials: "same-origin",
    signal,
    headers: {
      "Content-Type": "application/json",
      Accept: "text/event-stream",
      "X-CSRF-Token": getCsrfToken(),
    },
    body: JSON.stringify(payload),
  });

  if (!response.ok) {
    let errMsg = `Gagal memulai streaming (HTTP ${response.status}).`;
    try {
      const errBody = await response.json();
      if (errBody?.error) {
        errMsg = errBody.error;
      }
    } catch (_err) {
      // Keep generic message
    }
    throw new Error(errMsg);
  }

  if (!response.body) {
    throw new Error("Browser tidak mendukung streaming respons.");
  }

  const reader = response.body.getReader();
  const decoder = new TextDecoder("utf-8");
  let buffer = "";

  const processBlock = (rawBlock) => {
    const cleaned = rawBlock.replace(/\r\n/g, "\n").trim();
    if (!cleaned) {
      return;
    }
    let eventName = "message";
    const dataLines = [];
    for (const line of cleaned.split("\n")) {
      if (line.startsWith("event:")) {
        eventName = line.slice(6).trim();
      } else if (line.startsWith("data:")) {
        dataLines.push(line.slice(5).trim());
      }
    }
    if (dataLines.length === 0) {
      return;
    }
    try {
      const parsed = JSON.parse(dataLines.join("\n"));
      onEvent({ event: eventName, data: parsed });
    } catch (_err) {
      // Ignore malformed SSE frame
    }
  };

  try {
    while (true) {
      const { value, done } = await reader.read();
      if (done) {
        buffer += decoder.decode();
        break;
      }
      buffer += decoder.decode(value, { stream: true });
      const normalized = buffer.replace(/\r\n/g, "\n");
      const parts = normalized.split("\n\n");
      buffer = parts.pop() || "";
      for (const block of parts) {
        processBlock(block);
      }
    }
    if (buffer.trim()) {
      processBlock(buffer);
    }
  } finally {
    reader.releaseLock();
  }
}
