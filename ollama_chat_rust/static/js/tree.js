/** Pure helpers for conversation tree traversal and local-timezone history grouping. */

const ROOT_KEY = "__root__";

export function indexMessageTree(messages) {
  const messagesById = {};
  const childrenByParent = {};

  for (const msg of messages || []) {
    messagesById[msg.id] = msg;
    const pKey = msg.parent_id || ROOT_KEY;
    if (!childrenByParent[pKey]) {
      childrenByParent[pKey] = [];
    }
    childrenByParent[pKey].push(msg.id);
  }

  return { messagesById, childrenByParent };
}

export function resolveLeaf(messagesById, childrenByParent, startId) {
  let cursor = startId;
  const visited = new Set();
  while (cursor && !visited.has(cursor)) {
    visited.add(cursor);
    const children = childrenByParent[cursor];
    if (!children || children.length === 0) {
      return cursor;
    }
    cursor = children[children.length - 1];
  }
  return cursor || null;
}

export function buildActivePath(messagesById, childrenByParent, activeLeafId) {
  let leafId = activeLeafId;
  if (!leafId || !messagesById[leafId]) {
    const roots = childrenByParent[ROOT_KEY] || [];
    if (roots.length === 0) {
      return [];
    }
    leafId = resolveLeaf(messagesById, childrenByParent, roots[roots.length - 1]);
  }

  const path = [];
  const visited = new Set();
  let cursor = leafId;
  while (cursor && messagesById[cursor] && !visited.has(cursor)) {
    visited.add(cursor);
    const node = messagesById[cursor];
    path.push(node);
    cursor = node.parent_id;
  }
  return path.reverse();
}

export function getSiblingInfo(childrenByParent, message) {
  const pKey = message.parent_id || ROOT_KEY;
  const siblings = childrenByParent[pKey] || [message.id];
  const index = Math.max(0, siblings.indexOf(message.id));
  return {
    siblings,
    index,
    total: siblings.length,
  };
}

export function groupConversationsByDate(conversations) {
  const now = new Date();
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const msDay = 24 * 60 * 60 * 1000;

  const buckets = [
    { key: "pinned", label: "Disematkan", items: [] },
    { key: "today", label: "Hari Ini", items: [] },
    { key: "yesterday", label: "Kemarin", items: [] },
    { key: "week", label: "7 Hari Terakhir", items: [] },
    { key: "month", label: "30 Hari Terakhir", items: [] },
    { key: "older", label: "Lebih Lama", items: [] },
  ];

  for (const conv of conversations || []) {
    if (conv.pinned) {
      buckets[0].items.push(conv);
      continue;
    }
    const ts = Date.parse(conv.updated_at || conv.created_at || "");
    if (Number.isNaN(ts)) {
      buckets[5].items.push(conv);
      continue;
    }
    if (ts >= startOfToday) {
      buckets[1].items.push(conv);
    } else if (ts >= startOfToday - msDay) {
      buckets[2].items.push(conv);
    } else if (ts >= startOfToday - 7 * msDay) {
      buckets[3].items.push(conv);
    } else if (ts >= startOfToday - 30 * msDay) {
      buckets[4].items.push(conv);
    } else {
      buckets[5].items.push(conv);
    }
  }

  return buckets.filter((group) => group.items.length > 0);
}
