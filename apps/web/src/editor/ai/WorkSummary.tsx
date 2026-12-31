import type { NodeId, RunInfo } from "@vangogh/engine";
import { IconChevronRight, IconWaiting } from "@vangogh/ui/icons";
import { useState, type ReactNode } from "react";
import { checkedLine, transcriptWork } from "./transcript";

interface Props {
  info: RunInfo;
  nameOf?: (id: NodeId) => string;
  links?: (ids: readonly NodeId[]) => ReactNode;
}

/*
 * The work receipt. What is still open, and what only a person can confirm, stay in view.
 * Deliverables that passed fold into one line, with their details collapsed (C-01's
 * disclosure row, as the design check uses it).
 */
export function WorkSummary({ info, nameOf, links }: Props) {
  const [expanded, setExpanded] = useState(false);
  const work = transcriptWork(info, nameOf);
  if (!work || (!work.open.size && !work.linked.length && !work.notes.length && !work.note)) return null;
  const { linked, open, notes, note } = work;
  const passed = linked.filter(({ item }) => item.result?.state === "passed");
  const rest = linked.filter(entry => !passed.includes(entry));
  const line = passed.length ? checkedLine(passed.map(({ item }) => item)) : null;
  return (
    <div className="work-summary">
      {[...open].map(text => (
        <p key={text} className="run-card__note"><IconWaiting aria-hidden="true" /> Still open · {text}</p>
      ))}
      {rest.map(({ item, pending, look, evidence }) => (
        <div key={item.id} className="work-summary__item">
          {look ? <p className="run-card__note"><IconWaiting aria-hidden="true" /> {look}</p> : (
            <>
              <p className="run-card__note">
                {pending ? <><IconWaiting aria-hidden="true" /> Still open · {item.expected}</> : item.expected}
              </p>
              {evidence.map((text, i) => <p key={i}>{text}</p>)}
            </>
          )}
          {links?.(item.targets)}
        </div>
      ))}
      {notes.map(({ layers, names, text }, i) => (
        <div key={i} className="work-summary__item">
          <p className="run-card__note">{names ? null : <IconWaiting aria-hidden="true" />} {names && !links ? `${text} · ${names}` : text}</p>
          {names ? links?.(layers) : null}
        </div>
      ))}
      {line ? (
        <div className="rv-lint">
          <button type="button" className="rv-lint__line rv-lint__toggle" aria-expanded={expanded} title={line} onClick={() => setExpanded(o => !o)}>
            <IconChevronRight className="rv-lint__chevron" data-open={expanded || undefined} aria-hidden="true" />
            <span className="u-truncate">{line}</span>
          </button>
          {expanded ? (
            <div className="rv-lint__body">
              {passed.map(({ item, evidence }) => (
                <div key={item.id} className="work-summary__item">
                  <p className="run-card__note">{item.expected}</p>
                  {evidence.map((text, i) => <p key={i}>{text}</p>)}
                  {links?.(item.targets)}
                </div>
              ))}
            </div>
          ) : null}
        </div>
      ) : null}
      {note && !(info.work?.state === "unverified" && info.gate)
        ? <p className="run-card__note" data-tone="neutral">{note}</p> : null}
    </div>
  );
}
