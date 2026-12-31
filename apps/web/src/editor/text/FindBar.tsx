import { IconButton, Tooltip, toast } from "@vangogh/ui";
import { IconArrowDown, IconArrowUp, IconCase, IconClose, IconReplace, IconSearch, IconWholeWord } from "@vangogh/ui/icons";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { textGeometry } from "../canvas/SkiaCanvas";
import { revealRect } from "../canvas/viewport";
import { exec } from "../doc/actions";
import { worldBounds, worldTransform } from "../doc/geometry";
import { asSystem } from "../doc/selectionSteps";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { findMatches, useFind, type Match } from "./findReplace";
import { useEditor } from "../store";

/*
 * Find & replace (⌘F), Figma's text search on the current page: a floating bar over the canvas.
 * Enter / ⇧Enter step through matches (the layer is selected and scrolled into view; matches are
 * highlighted on the canvas where the engine draws their characters), Replace changes the current match
 * (`text.findReplace {nth}`), Replace all every match on the page — each one undoable step.
 */

/**
 * The matches on the canvas: boxes where the engine draws their characters (per line, in each
 * layer's own box, placed by its transform and the view), the current one stronger.
 */
function FindHighlights({ matches, current }: { matches: readonly Match[]; current: number }) {
  const viewport = useEditor((s) => s.viewport);
  const version = useDoc((s) => s.version);
  const [root, setRoot] = useState<DOMRect | null>(null);
  useLayoutEffect(() => setRoot(document.querySelector("[data-canvas-root]")?.getBoundingClientRect() ?? null), [viewport]);
  // The engine applies the document as it arrives: measure again on the next frame.
  const [, setFrame] = useState(0);
  useEffect(() => {
    const f = requestAnimationFrame(() => setFrame((n) => n + 1));
    return () => cancelAnimationFrame(f);
  }, [matches, version]);
  const doc = docSnapshot().doc;
  if (!doc || !root) return null;
  const { zoom: z, panX, panY } = viewport;
  return (
    <div className="find-highlights" style={{ left: root.left, top: root.top, width: root.width, height: root.height }} aria-hidden="true">
      {matches.map((m, i) => {
        const g = doc.get(m.id) ? textGeometry(m.id, m.start, m.end) : null;
        if (!g?.rects.length) return null;
        const w = worldTransform(doc, m.id);
        return (
          <div
            key={`${m.id}:${m.start}`}
            className="find-hl"
            data-current={i === current || undefined}
            style={{ transform: `matrix(${w.a * z}, ${w.b * z}, ${w.c * z}, ${w.d * z}, ${w.e * z + panX}, ${w.f * z + panY})` }}
          >
            {g.rects.map(([x, y, rw, rh], k) => (
              <span key={k} style={{ left: x, top: y, width: rw, height: rh }} />
            ))}
          </div>
        );
      })}
    </div>
  );
}

export function FindReplace() {
  const open = useFind((s) => s.open);
  if (!open) return null;
  return <FindBar />;
}

function FindBar() {
  const close = useFind((s) => s.close);
  const focusTick = useFind((s) => s.focusTick);
  const pageId = useEditor((s) => s.pageId);
  const doc = useDoc((s) => s.doc);
  // The mirror updates in place; `version` changes with every applied transaction.
  const version = useDoc((s) => s.version);
  const [query, setQuery] = useState("");
  const [replacement, setReplacement] = useState("");
  const [matchCase, setMatchCase] = useState(false);
  const [wholeWord, setWholeWord] = useState(false);
  const [current, setCurrent] = useState(0);
  /** Whether the current match has been shown (the first Enter shows it, later ones move on). */
  const [shown, setShown] = useState(false);
  const findRef = useRef<HTMLInputElement>(null);

  const matches = useMemo(() => (doc && pageId ? findMatches(doc, pageId, query, { matchCase, wholeWord }) : []), [doc, version, pageId, query, matchCase, wholeWord]);
  const index = matches.length ? Math.min(current, matches.length - 1) : -1;

  useLayoutEffect(() => {
    findRef.current?.focus();
    findRef.current?.select();
  }, [focusTick]);


  const go = (i: number) => {
    if (!matches.length) return;
    const next = (i + matches.length) % matches.length;
    setCurrent(next);
    setShown(true);
    const m = matches[next]!;
    // Going through matches shows them; it isn't a selection the person made (no undo step, UF2.24).
    asSystem(() => useEditor.getState().select([m.id]));
    const d = docSnapshot().doc;
    if (d?.get(m.id)) revealRect(worldBounds(d, m.id));
  };

  const options = { find: query, matchCase, wholeWord, scope: pageId ? [pageId] : [] };
  const replaceOne = async () => {
    if (index < 0) return;
    await exec("text.findReplace", { ...options, replace: replacement, nth: index });
  };
  const replaceAll = async () => {
    if (!matches.length) return;
    const n = matches.length;
    const r = await exec("text.findReplace", { ...options, replace: replacement });
    if (r) toast({ tone: "success", title: n === 1 ? "Replaced 1 match" : `Replaced ${n} matches`, description: "⌘Z undoes it." });
  };

  const onKey = (e: React.KeyboardEvent, enter: () => void) => {
    e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      close();
    } else if (e.key === "Enter") {
      e.preventDefault();
      enter();
    }
  };
  const status = !query ? "" : matches.length ? `${index + 1} of ${matches.length}` : "No results";

  return (
    <>
    <FindHighlights matches={matches} current={index} />
    <div
      className="find-bar"
      role="search"
      aria-label="Find and replace"
      onKeyDown={(e) => {
        // Esc anywhere in the bar (its buttons too) closes it, not the canvas's Esc (deselect).
        if (e.key !== "Escape") return;
        e.stopPropagation();
        e.preventDefault();
        close();
      }}
    >
      <div className="find-bar__row">
        <IconSearch className="find-bar__icon" aria-hidden />
        <input
          ref={findRef}
          className="find-bar__input"
          aria-label="Find"
          placeholder="Find"
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setCurrent(0);
            setShown(false);
          }}
          onKeyDown={(e) => onKey(e, () => go(!shown ? index : e.shiftKey ? index - 1 : index + 1))}
        />
        <span className="find-bar__count u-num" aria-live="polite" data-empty={query && !matches.length ? "" : undefined}>
          {status}
        </span>
        <IconButton label="Previous match" icon={<IconArrowUp />} size="sm" disabled={!matches.length} onClick={() => go(index - 1)} />
        <IconButton label="Next match" icon={<IconArrowDown />} size="sm" disabled={!matches.length} onClick={() => go(index + 1)} />
        <IconButton label="Match case" icon={<IconCase />} size="sm" active={matchCase} aria-pressed={matchCase} onClick={() => setMatchCase((v) => !v)} />
        <IconButton label="Whole words" icon={<IconWholeWord />} size="sm" active={wholeWord} aria-pressed={wholeWord} onClick={() => setWholeWord((v) => !v)} />
        <IconButton label="Close find" icon={<IconClose />} size="sm" onClick={close} />
      </div>
      <div className="find-bar__row">
        <IconReplace className="find-bar__icon" aria-hidden />
        <input
          className="find-bar__input"
          aria-label="Replace with"
          placeholder="Replace with"
          value={replacement}
          onChange={(e) => setReplacement(e.target.value)}
          onKeyDown={(e) => onKey(e, () => void replaceOne())}
        />
        <Tooltip content="Replace the current match">
          <button type="button" className="find-bar__btn" disabled={index < 0} onClick={() => void replaceOne()}>
            Replace
          </button>
        </Tooltip>
        <Tooltip content="Replace every match on this page">
          <button type="button" className="find-bar__btn" disabled={!matches.length} onClick={() => void replaceAll()}>
            All
          </button>
        </Tooltip>
      </div>
    </div>
    </>
  );
}
