/** Immutable pub/sub application store. */

const defaultModelMeta =
  document.querySelector('meta[name="default-model"]')?.getAttribute("content") ||
  "hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M";

export const IDLE_STREAM = Object.freeze({
  active: false,
  runId: null,
  streamId: null,
  conversationId: null,
  assistantMessageId: null,
  abortController: null,
  thinkingStartedAt: 0,
});

const initialState = Object.freeze({
  theme: document.documentElement.getAttribute("data-theme") || "dark",
  authLoaded: false,
  user: null,
  oidc: Object.freeze({ enabled: false, issuer_url: "", label: "SSO BPS" }),
  health: null,
  models: [],
  selectedModel: defaultModelMeta,
  thinkEnabled: true,
  tools: Object.freeze({
    notebook: false,
    database: false,
    internet: false,
    lan: false,
  }),
  notebookSources: [],
  dbConnections: [],
  adminUsers: [],
  settings: null,
  conversations: [],
  searchQuery: "",
  activeConversationId: null,
  temporaryMode: false,
  messagesById: {},
  childrenByParent: {},
  activeLeafId: null,
  pendingAttachments: [],
  editingMessageId: null,
  stream: IDLE_STREAM,
});

let currentState = initialState;
const listeners = new Set();

export function getState() {
  return currentState;
}

export function setState(updater) {
  const patch = typeof updater === "function" ? updater(currentState) : updater;
  if (!patch || typeof patch !== "object") {
    return currentState;
  }
  const prev = currentState;
  currentState = Object.freeze({ ...currentState, ...patch });
  for (const listener of listeners) {
    listener(currentState, prev);
  }
  return currentState;
}

export function subscribe(listener) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function getSelectedModelInfo(state = currentState) {
  return state.models.find((m) => m.name === state.selectedModel) || null;
}
