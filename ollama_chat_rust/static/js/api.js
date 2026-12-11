/** CSRF-aware API client, Blob export downloader, and POST ReadableStream SSE parser. */

function getCsrfToken() {
  return document.querySelector('meta[name="csrf-token"]')?.getAttribute("content") || "";
}

export function setCsrfToken(token) {
  const meta = document.querySelector('meta[name="csrf-token"]');
  if (meta && token) {
    meta.setAttribute("content", token);
  }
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

// Auth & User Management
export const fetchAuthMe = () => requestJson("/api/auth/me");
export const loginLocal = (username, password) =>
  requestJson("/api/auth/login", { method: "POST", body: JSON.stringify({ username, password }) });
export const logoutSession = () => requestJson("/api/auth/logout", { method: "POST", body: JSON.stringify({}) });
export const changeOwnPassword = (current_password, new_password) =>
  requestJson("/api/auth/password", {
    method: "POST",
    body: JSON.stringify({ current_password, new_password }),
  });

export const adminListUsers = () => requestJson("/api/admin/users");
export const adminCreateUser = (payload) =>
  requestJson("/api/admin/users", { method: "POST", body: JSON.stringify(payload) });
export const adminUpdateUser = (userId, patch) =>
  requestJson(`/api/admin/users/${encodeURIComponent(userId)}`, {
    method: "PATCH",
    body: JSON.stringify(patch),
  });
export const adminDeleteUser = (userId) =>
  requestJson(`/api/admin/users/${encodeURIComponent(userId)}`, { method: "DELETE" });

// Models & Health
export const fetchHealth = () => requestJson("/api/health");
export const fetchModels = (forceRefresh = false) =>
  requestJson(forceRefresh ? "/api/models?refresh=1" : "/api/models");

// Conversations
export const fetchConversations = (query = "") => {
  const trimmed = query.trim();
  return requestJson(trimmed ? `/api/conversations?q=${encodeURIComponent(trimmed)}` : "/api/conversations");
};
export const fetchConversationDetail = (id) =>
  requestJson(`/api/conversations/${encodeURIComponent(id)}`);
export const updateConversation = (id, patch) =>
  requestJson(`/api/conversations/${encodeURIComponent(id)}`, {
    method: "PATCH",
    body: JSON.stringify(patch),
  });
export const deleteConversation = (id) =>
  requestJson(`/api/conversations/${encodeURIComponent(id)}`, { method: "DELETE" });
export const clearAllConversations = () => requestJson("/api/conversations", { method: "DELETE" });

export async function downloadConversationExport(conversationId, format, fallbackTitle = "obrolan") {
  const url = `/api/conversations/${encodeURIComponent(conversationId)}/export?format=${encodeURIComponent(format)}`;
  const resp = await fetch(url, { credentials: "same-origin" });
  if (!resp.ok) {
    let msg = `Gagal mengekspor obrolan (HTTP ${resp.status}).`;
    try {
      const err = await resp.json();
      if (err?.error) {
        msg = err.error;
      }
    } catch (_e) {
      // Ignore parse error
    }
    throw new Error(msg);
  }
  const blob = await resp.blob();
  const disp = resp.headers.get("Content-Disposition") || "";
  const match = disp.match(/filename="([^"]+)"/);
  const filename = match ? match[1] : `${fallbackTitle}.${format}`;
  const blobUrl = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = blobUrl;
  link.download = filename;
  document.body.appendChild(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(blobUrl), 1000);
}

// NotebookLM Sources
export const fetchNotebookSources = () => requestJson("/api/notebook/sources");
export const uploadNotebookSource = (payload) =>
  requestJson("/api/notebook/sources", { method: "POST", body: JSON.stringify(payload) });
export const fetchNotebookSourceDetail = (sourceId) =>
  requestJson(`/api/notebook/sources/${encodeURIComponent(sourceId)}`);
export const toggleNotebookSource = (sourceId, enabled) =>
  requestJson(`/api/notebook/sources/${encodeURIComponent(sourceId)}`, {
    method: "PATCH",
    body: JSON.stringify({ enabled }),
  });
export const deleteNotebookSource = (sourceId) =>
  requestJson(`/api/notebook/sources/${encodeURIComponent(sourceId)}`, { method: "DELETE" });

// Database Connectors (MySQL / PostgreSQL)
export const fetchDbConnections = () => requestJson("/api/db-connections");
export const createDbConnection = (payload) =>
  requestJson("/api/db-connections", { method: "POST", body: JSON.stringify(payload) });
export const updateDbConnection = (connId, patch) =>
  requestJson(`/api/db-connections/${encodeURIComponent(connId)}`, {
    method: "PATCH",
    body: JSON.stringify(patch),
  });
export const testDbConnection = (connId) =>
  requestJson(`/api/db-connections/${encodeURIComponent(connId)}/test`, {
    method: "POST",
    body: JSON.stringify({}),
  });
export const deleteDbConnection = (connId) =>
  requestJson(`/api/db-connections/${encodeURIComponent(connId)}`, { method: "DELETE" });

// Settings & Stop
export const fetchSettings = () => requestJson("/api/settings");
export const saveSettings = (patch) =>
  requestJson("/api/settings", { method: "PATCH", body: JSON.stringify(patch) });
export const resetSettings = () =>
  requestJson("/api/settings/reset", { method: "POST", body: JSON.stringify({}) });

export function stopStreamOnServer(streamId) {
  if (!streamId) {
    return Promise.resolve({ cancelled: false });
  }
  return requestJson("/api/chat/stop", {
    method: "POST",
    body: JSON.stringify({ stream_id: streamId }),
  }).catch(() => ({ cancelled: false }));
}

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
      // Keep default error
    }
    const error = new Error(errMsg);
    error.status = response.status;
    throw error;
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
        dataLines.push(line.startsWith("data: ") ? line.slice(6) : line.slice(5));
      }
    }
    if (dataLines.length === 0) {
      return;
    }
    try {
      const parsed = JSON.parse(dataLines.join("\n"));
      onEvent({ event: eventName, data: parsed });
    } catch (_err) {
      // Ignore keepalive comments or malformed JSON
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
