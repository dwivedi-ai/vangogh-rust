/*
 * DOM ↔ UTF-16 offset mapping for the in-place text editor. The editor's content is the element
 * tree from `richTextHtml.tsx`: paragraphs (`data-p`) holding text spans (`data-s` = the span's
 * start offset) and list markers (`data-marker`, not part of the text). An empty paragraph is a
 * span holding a <br>. A line separator (U+2028, ⇧Enter) is a `<br data-ls>`: one character; a
 * `<br data-fill>` after a trailing one is none.
 */

/** A line separator's `<br data-ls>` (one character of the text). */
const isSeparator = (n: Node): boolean => n.nodeType === Node.ELEMENT_NODE && (n as Element).tagName === "BR" && (n as Element).hasAttribute("data-ls");
/** The span of an empty paragraph: just a placeholder `<br>` (no characters). */
const isEmptyLine = (span: Element): boolean => span.childNodes.length === 1 && span.firstChild!.nodeName === "BR" && !isSeparator(span.firstChild!);

const textLength = (n: Node): number => {
  if (n.nodeType === Node.TEXT_NODE) return (n as Text).data.length;
  if (isSeparator(n)) return 1;
  if ((n as Element).hasAttribute?.("data-marker")) return 0;
  let len = 0;
  n.childNodes.forEach((c) => (len += textLength(c)));
  return len;
};

function closest(n: Node | null, attr: string, root: Element): Element | null {
  while (n && n !== root) {
    if (n.nodeType === Node.ELEMENT_NODE && (n as Element).hasAttribute(attr)) return n as Element;
    n = n.parentNode;
  }
  return null;
}

function paragraphRange(p: Element): { start: number; end: number } {
  const spans = [...p.querySelectorAll("[data-s]")];
  const start = Number(spans[0]?.getAttribute("data-s") ?? 0);
  const last = spans.at(-1);
  const end = last ? Number(last.getAttribute("data-s")) + (isEmptyLine(last) ? 0 : textLength(last)) : start;
  return { start, end };
}

/** The text offset of a DOM position (`node`, `offset`) inside `root`. */
export function domToOffset(root: Element, node: Node, offset: number): number {
  const span = closest(node, "data-s", root);
  if (span) {
    const base = Number(span.getAttribute("data-s"));
    if (isEmptyLine(span)) return base;
    // Count text (and separators) before the position inside the span.
    let count = 0;
    const walk = (n: Node): boolean => {
      if (n === node) {
        if (n.nodeType === Node.TEXT_NODE) count += offset;
        else for (let i = 0; i < offset && i < n.childNodes.length; i++) count += textLength(n.childNodes[i]!);
        return true;
      }
      if (n.nodeType === Node.TEXT_NODE || isSeparator(n)) {
        count += textLength(n);
        return false;
      }
      for (const c of n.childNodes) if (walk(c)) return true;
      return false;
    };
    walk(span);
    return base + count;
  }
  const para = closest(node, "data-p", root) ?? (node.nodeType === Node.ELEMENT_NODE && (node as Element).hasAttribute("data-p") ? (node as Element) : null);
  if (para) {
    const { start, end } = paragraphRange(para);
    // Element offsets inside a paragraph: before the first text span = start, else the end.
    const kids = [...para.childNodes];
    const before = kids.slice(0, offset).some((k) => (k as Element).hasAttribute?.("data-s"));
    return before ? end : start;
  }
  // The root (or a wrapper): before or after everything.
  const paras = [...root.querySelectorAll("[data-p]")];
  if (paras.length === 0) return 0;
  const target = node.childNodes[offset];
  if (!target || offset >= node.childNodes.length) return paragraphRange(paras.at(-1)!).end;
  const firstAfter = paras.find((p) => target === p || target.contains(p) || p.contains(target));
  return firstAfter ? paragraphRange(firstAfter).start : 0;
}

/** A DOM position for text offset `i` (end-of-span affinity at run boundaries). */
export function offsetToDom(root: Element, i: number): { node: Node; offset: number } {
  const spans = [...root.querySelectorAll("[data-s]")];
  let best: Element | null = null;
  for (const s of spans) {
    const start = Number(s.getAttribute("data-s"));
    const len = isEmptyLine(s) ? 0 : textLength(s);
    if (i >= start && i <= start + len) {
      best = s;
      // Prefer the span where the offset is strictly inside; at a boundary keep the earlier one
      // unless the next span starts a new paragraph exactly here.
      if (i < start + len) break;
      if (len === 0) break;
    }
  }
  if (!best) {
    const last = spans.at(-1);
    if (!last) return { node: root, offset: 0 };
    best = last;
    i = Number(last.getAttribute("data-s")) + textLength(last);
  }
  if (isEmptyLine(best)) return { node: best, offset: 0 };
  let rest = i - Number(best.getAttribute("data-s"));
  // Text nodes and separators, in order; a position before a separator is the one ending its line.
  const walker = document.createTreeWalker(best, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT, {
    acceptNode: (n) => (n.nodeType === Node.TEXT_NODE || isSeparator(n) ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP),
  });
  let n = walker.nextNode();
  let last: { node: Node; offset: number } | null = null;
  while (n) {
    if (n.nodeType === Node.TEXT_NODE) {
      const t = n as Text;
      if (rest <= t.data.length) return { node: t, offset: rest };
      rest -= t.data.length;
      last = { node: t, offset: t.data.length };
    } else {
      const parent = n.parentNode!;
      const at = [...parent.childNodes].indexOf(n as ChildNode);
      if (rest === 0) return { node: parent, offset: at };
      rest -= 1;
      last = { node: parent, offset: at + 1 };
    }
    n = walker.nextNode();
  }
  return last ?? { node: best, offset: 0 };
}

/** The current selection inside `root` as text offsets (anchor/focus keep the direction). */
export function readSelection(root: Element): { anchor: number; focus: number } | null {
  const sel = root.ownerDocument.getSelection();
  if (!sel || !sel.anchorNode || !sel.focusNode || !root.contains(sel.anchorNode) || !root.contains(sel.focusNode)) return null;
  return { anchor: domToOffset(root, sel.anchorNode, sel.anchorOffset), focus: domToOffset(root, sel.focusNode, sel.focusOffset) };
}

/** Select text offsets anchor → focus inside `root`. */
export function writeSelection(root: Element, anchor: number, focus: number) {
  const sel = root.ownerDocument.getSelection();
  if (!sel) return;
  const a = offsetToDom(root, anchor);
  const f = offsetToDom(root, focus);
  try {
    sel.setBaseAndExtent(a.node, a.offset, f.node, f.offset);
  } catch {
    // Positions can be stale for a frame while React re-renders; the next sync fixes them.
  }
}

/** The text offset under a client point (where a click puts the caret), or null outside `root`. */
export function offsetAtPoint(root: Element, p: { x: number; y: number }): number | null {
  const doc = root.ownerDocument as Document & {
    caretPositionFromPoint?: (x: number, y: number) => { offsetNode: Node; offset: number } | null;
  };
  let at: { node: Node; offset: number } | null = null;
  const pos = doc.caretPositionFromPoint?.(p.x, p.y);
  if (pos) at = { node: pos.offsetNode, offset: pos.offset };
  else {
    const r = doc.caretRangeFromPoint?.(p.x, p.y);
    if (r) at = { node: r.startContainer, offset: r.startOffset };
  }
  return at && root.contains(at.node) ? domToOffset(root, at.node, at.offset) : null;
}

/** Text offsets of a static range from `beforeinput`'s getTargetRanges(). */
export function rangeToOffsets(root: Element, r: { startContainer: Node; startOffset: number; endContainer: Node; endOffset: number }) {
  const a = domToOffset(root, r.startContainer, r.startOffset);
  const b = domToOffset(root, r.endContainer, r.endOffset);
  return { start: Math.min(a, b), end: Math.max(a, b) };
}
