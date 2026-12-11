/** Pure immutable helpers for mutating the normalized conversation tree in the store. */

const ROOT_KEY = "__root__";

export const IDLE_STREAM = Object.freeze({
  active: false,
  runId: null,
  streamId: null,
  conversationId: null,
  assistantMessageId: null,
  abortController: null,
  thinkingStartedAt: 0,
});

export function snapshotTree(state) {
  return {
    messagesById: state.messagesById,
    childrenByParent: state.childrenByParent,
    activeLeafId: state.activeLeafId,
  };
}

export function appendMessage(tree, message) {
  const pKey = message.parent_id || ROOT_KEY;
  const existing = tree.childrenByParent[pKey] || [];
  return {
    messagesById: { ...tree.messagesById, [message.id]: message },
    childrenByParent: {
      ...tree.childrenByParent,
      [pKey]: existing.includes(message.id) ? existing : [...existing, message.id],
    },
    activeLeafId: message.id,
  };
}

export function renameMessage(tree, oldId, newId, extraPatch = {}) {
  const original = tree.messagesById[oldId];
  if (!original || oldId === newId) {
    return tree;
  }
  const messagesById = {};
  for (const [id, node] of Object.entries(tree.messagesById)) {
    if (id === oldId) {
      messagesById[newId] = { ...node, ...extraPatch, id: newId };
    } else if (node.parent_id === oldId) {
      messagesById[id] = { ...node, parent_id: newId };
    } else {
      messagesById[id] = node;
    }
  }
  const childrenByParent = {};
  for (const [parentKey, list] of Object.entries(tree.childrenByParent)) {
    childrenByParent[parentKey === oldId ? newId : parentKey] = list.map((id) => (id === oldId ? newId : id));
  }
  return {
    messagesById,
    childrenByParent,
    activeLeafId: tree.activeLeafId === oldId ? newId : tree.activeLeafId,
  };
}

export function patchMessage(messagesById, messageId, patchFn) {
  const target = messagesById[messageId];
  if (!target) {
    return null;
  }
  return { ...messagesById, [messageId]: { ...target, ...patchFn(target) } };
}
