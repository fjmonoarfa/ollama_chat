/** 100% offline XSS-safe Markdown renderer (vendored marked + DOMPurify + highlight.js). */

import { Marked } from "../vendor/marked.esm.js";
import DOMPurify from "../vendor/purify.es.mjs";
import hljs from "../vendor/highlight.esm.js";
import { copyTextToClipboard } from "./ui_helpers.js";

const markedInstance = new Marked({ gfm: true, breaks: true });

const CODE_LANG_CLASS_RE = /^language-[A-Za-z0-9_+-]+$/;
const HLJS_CLASS_RE = /^hljs(?:-[A-Za-z0-9_-]+)?$/;
const MAX_AUTO_HIGHLIGHT_CHARS = 20000;

// Strip all classes except code language hints and highlight.js token classes (prevents UI redressing)
DOMPurify.addHook("afterSanitizeAttributes", (node) => {
  if (node.tagName === "A") {
    node.setAttribute("target", "_blank");
    node.setAttribute("rel", "noopener noreferrer");
  }
  if (!node.hasAttribute || !node.hasAttribute("class")) {
    return;
  }
  const pattern = node.tagName === "CODE" ? CODE_LANG_CLASS_RE : node.tagName === "SPAN" ? HLJS_CLASS_RE : null;
  const kept = pattern ? node.className.split(/\s+/).filter((cls) => pattern.test(cls)) : [];
  if (kept.length > 0) {
    node.className = kept.join(" ");
  } else {
    node.removeAttribute("class");
  }
});

const MARKDOWN_SANITIZE_CONFIG = {
  ALLOWED_TAGS: [
    "p", "br", "hr", "h1", "h2", "h3", "h4", "h5", "h6",
    "strong", "b", "em", "i", "del", "s", "u", "mark", "sub", "sup",
    "ul", "ol", "li", "blockquote", "pre", "code", "a",
    "table", "thead", "tbody", "tfoot", "tr", "th", "td", "details", "summary",
  ],
  ALLOWED_ATTR: ["href", "title", "class", "colspan", "rowspan", "align", "open", "start"],
  ALLOW_DATA_ATTR: false,
  ALLOW_ARIA_ATTR: false,
  ALLOWED_URI_REGEXP: /^(?:https?|mailto):/i,
};

const HIGHLIGHT_SANITIZE_CONFIG = {
  ALLOWED_TAGS: ["span"],
  ALLOWED_ATTR: ["class"],
  ALLOW_DATA_ATTR: false,
};

function highlightCodeElement(codeEl, langName) {
  const raw = codeEl.textContent || "";
  let html = null;
  if (langName && hljs.getLanguage(langName)) {
    html = hljs.highlight(raw, { language: langName, ignoreIllegals: true }).value;
  } else if (raw.length <= MAX_AUTO_HIGHLIGHT_CHARS) {
    html = hljs.highlightAuto(raw).value;
  }
  if (html !== null) {
    codeEl.innerHTML = DOMPurify.sanitize(html, HIGHLIGHT_SANITIZE_CONFIG);
  }
}

function buildCodeHeader(langName, getCodeText) {
  const header = document.createElement("div");
  header.className = "code-block-header";

  const langSpan = document.createElement("span");
  langSpan.className = "code-lang-label";
  langSpan.textContent = langName || "teks";

  const copyBtn = document.createElement("button");
  copyBtn.type = "button";
  copyBtn.className = "copy-code-btn";
  copyBtn.textContent = "Salin kode";
  copyBtn.addEventListener("click", async () => {
    const copied = await copyTextToClipboard(getCodeText());
    copyBtn.textContent = copied ? "Tersalin!" : "Gagal menyalin";
    window.setTimeout(() => {
      copyBtn.textContent = "Salin kode";
    }, 1800);
  });

  header.append(langSpan, copyBtn);
  return header;
}

function decorateCodeBlocks(container, highlightCode) {
  for (const pre of Array.from(container.querySelectorAll("pre"))) {
    if (pre.parentElement?.classList.contains("code-block-wrap")) {
      continue;
    }
    const codeEl = pre.querySelector("code");
    const langMatch = (codeEl?.className || "").match(/language-([A-Za-z0-9_+-]+)/);
    const langName = langMatch ? langMatch[1] : "";

    if (highlightCode && codeEl) {
      try {
        highlightCodeElement(codeEl, langName);
      } catch (_err) {
        // Keep plain escaped text on highlighter failure
      }
    }

    const wrapper = document.createElement("div");
    wrapper.className = "code-block-wrap";
    const header = buildCodeHeader(langName, () => (codeEl || pre).textContent || "");
    pre.parentNode.insertBefore(wrapper, pre);
    wrapper.append(header, pre);
  }
}

export function renderSafeMarkdownInto(container, markdownText, { highlightCode = true } = {}) {
  const rawHtml = markedInstance.parse(markdownText || "");
  container.innerHTML = DOMPurify.sanitize(rawHtml, MARKDOWN_SANITIZE_CONFIG);
  decorateCodeBlocks(container, highlightCode);
}
