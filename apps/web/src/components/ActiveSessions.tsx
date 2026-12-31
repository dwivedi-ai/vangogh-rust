import { Button } from "@vangogh/ui";
import { IconArrowRight, IconChevronLeft, IconChevronRight } from "@vangogh/ui/icons";
import { useLayoutEffect, useRef, useState } from "react";
import { useAllSessions } from "../api/queries";
import type { ActiveSession } from "../api/types";
import { plural } from "../lib/text";
import { Link } from "../navigation";
import { NightSky, useSessionFile, useSuggestionShot } from "./SessionArt";

/** Sessions waiting on a review decision that Home can open (a session needs a file to open in), oldest first. */
function useWaitingReviews() {
  const list = useAllSessions().data;
  return list
    ?.filter(s => s.state === "review" && s.pending > 0 && s.fileIds.length)
    .sort((a, b) => a.updatedAt.localeCompare(b.updatedAt));
}

/** True while a session waits for review: it then owns Home's primary action (Q-01). */
export function useReviewOutstanding() {
  return !!useWaitingReviews()?.length;
}

/** How many cards fit side by side: two from the width two cards need (Home 7:1, 548 each, 16 apart). */
const TWO_UP = 860;

/** Loads a session's screen and file name before its card shows (the neighbouring pages), so paging
 * shows finished cards instead of empty art that widens when its screenshot arrives. */
function Warm({ session }: { session: ActiveSession }) {
  useSuggestionShot(session);
  useSessionFile(session);
  return null;
}

/** One waiting session (Home 7:93 / 10:115): its screen in the night sky, the title, where it is, and its review key. */
function ReviewCard({ session }: { session: ActiveSession }) {
  const shot = useSuggestionShot(session);
  const { fileId, fileName } = useSessionFile(session);
  const shape = shot && shot.w > shot.h ? "landscape" : "portrait";
  return (
    <article className="review-card">
      <NightSky shape={shape}>
        {shot ? <img className="review-card__shot" src={shot.src} alt="" /> : null}
      </NightSky>
      <div className="review-card__text">
        <h3 className="review-card__title" title={session.name}>{session.name}</h3>
        <p className="review-card__where u-truncate">{fileName ? `${session.projectName}  /  ${fileName}` : session.projectName}</p>
        <Link className="bui-btn review-card__key" data-variant="primary" data-size="md"
          to="/files/$fileId" params={{ fileId }} search={{ session: session.id }}>
          {"Review " + plural(session.pending, "suggestion")}<IconArrowRight aria-hidden="true" />
        </Link>
      </div>
    </article>
  );
}

/**
 * Home · Ready for review (7:91, 10:101): the sessions waiting on the person, oldest first, one row of
 * equal cards with the same primary key. The count is plain text; the arrows show only when there are more
 * than fit; All sessions opens the full list. Running work isn't a card: it needs nothing from the person.
 */
export function ActiveSessions() {
  const list = useWaitingReviews();
  const ref = useRef<HTMLElement>(null);
  const [perPage, setPerPage] = useState(2);
  const [page, setPage] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setPerPage(el.clientWidth >= TWO_UP ? 2 : 1));
    ro.observe(el);
    return () => ro.disconnect();
  }, [!!list?.length]);
  if (!list?.length) return null;
  const pages = Math.ceil(list.length / perPage);
  const at = Math.min(page, pages - 1);
  const shown = list.slice(at * perPage, at * perPage + perPage);
  return (
    <section ref={ref} className="review-queue" aria-labelledby="review-queue-title">
      <div className="review-queue__head">
        <h2 id="review-queue-title" className="review-queue__title">
          Ready for review <span className="review-queue__count">{list.length}</span>
        </h2>
        {pages > 1 ? (
          <div className="review-queue__pager">
            <Button variant="secondary" icon={<IconChevronLeft />} aria-label="Previous sessions" disabled={at === 0} onClick={() => setPage(at - 1)} />
            <Button variant="secondary" icon={<IconChevronRight />} aria-label="Next sessions" disabled={at >= pages - 1} onClick={() => setPage(at + 1)} />
          </div>
        ) : null}
        <Link className="bui-btn review-queue__all" data-variant="ghost" data-size="md" to="/sessions">
          All sessions<IconArrowRight aria-hidden="true" />
        </Link>
      </div>
      <div className="review-queue__cards" data-per-page={perPage}>
        {shown.map(s => <ReviewCard key={s.id} session={s} />)}
      </div>
      {[...list.slice(Math.max(0, at - 1) * perPage, at * perPage), ...list.slice((at + 1) * perPage, (at + 2) * perPage)].map(s => <Warm key={s.id} session={s} />)}
    </section>
  );
}
