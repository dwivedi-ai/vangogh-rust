import { thumbnailUrl } from "../../api/thumbnail";
import { DocMirror, type NodeId } from "@vangogh/engine";
import { Button, EmptyState, IconButton, Input, Select, Skeleton, toast } from "@vangogh/ui";
import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useParams } from "../../navigation";
import { IconArrowUpRight, IconChevronRight, IconClose, IconComment, IconDownload, IconSearch, IconSessions, IconSuccess } from "@vangogh/ui/icons";
import { memo, useMemo, useState, type KeyboardEvent, type MouseEvent } from "react";
import { api } from "../../api";
import { errorMessage, useFile } from "../../api/queries";
import { PageHeader } from "../../components/AppLayout";
import { CollectionEmpty } from "../../components/CollectionEmpty";
import { DEFAULT_EXPORT, exportAndDownload } from "../../editor/export";
import { useEditor } from "../../editor/store";
import { plural } from "../../lib/text";
import { collectScreens, filterScreens, groupScreens, type ScreenCard, type ScreenGroupBy } from "./screens";

const fmt = (v: number) => String(Math.round(v * 100) / 100);

/**
 * A screen's picture: the server's native rendering (`/thumbnail?node=`, P1.7.3b; `v` = the
 * file's saved version, so a new save fetches a new picture). Until it has loaded (or if it can't
 * be had, as with the mock API) the card shows the screen's shape on the preview mat, so it never
 * changes size.
 */
const Thumb = memo(function Thumb({ card, fileId, version }: { card: ScreenCard; fileId: string; version: string | null }) {
  const b = card.bounds;
  const src = thumbnailUrl(fileId, card.id, version);
  const [loaded, setLoaded] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const shown = loaded === src;
  return (
    <div className="screen-card__thumb" data-native={shown || undefined}>
      {!shown ? (
        <svg viewBox={`0 0 ${Math.max(b.w, 1)} ${Math.max(b.h, 1)}`} preserveAspectRatio="xMidYMid meet" aria-hidden="true">
          <rect className="screen-card__placeholder" width={Math.max(b.w, 1)} height={Math.max(b.h, 1)} />
        </svg>
      ) : null}
      {failed !== src ? (
        <img className="screen-card__img" src={src} alt="" draggable={false} loading="lazy" decoding="async" onLoad={() => setLoaded(src)} onError={() => setFailed(src)} />
      ) : null}
    </div>
  );
});

/**
 * Screens overview (docs/15 § 4, TODO P1.7.4): every screen of a file as a card, grouped by page
 * or device. Click selects (Shift/⌘ adds), double-click or Enter opens the file zoomed to it,
 * and selected screens export with their saved settings (1x PNG when they have none).
 */
export function ScreensPage() {
  const fileId = useParams("fileId");
  const navigate = useNavigate();
  const file = useFile(fileId);
  const docQ = useQuery({ queryKey: ["document", fileId, "overview"], queryFn: () => api.getDocument(fileId), staleTime: 0, retry: false });
  const threads = useQuery({ queryKey: ["comments", fileId], queryFn: () => api.listComments(fileId) });
  const [groupBy, setGroupBy] = useState<ScreenGroupBy>("page");
  const [selected, setSelected] = useState<NodeId[]>([]);
  const [exporting, setExporting] = useState(false);
  const [query, setQuery] = useState("");

  const doc = useMemo(() => (docQ.data ? new DocMirror(docQ.data) : null), [docQ.data]);
  const cards = useMemo(() => (doc ? collectScreens(doc, threads.data ?? []) : []), [doc, threads.data]);
  const hasSections = useMemo(() => cards.some((c) => c.sectionId), [cards]);
  // "Group by section" is offered while the file has sections; without them it falls back to pages.
  const grouping: ScreenGroupBy = groupBy === "section" && !hasSections ? "page" : groupBy;
  const shown = useMemo(() => filterScreens(cards, query), [cards, query]);
  const groups = useMemo(() => groupScreens(shown, grouping), [shown, grouping]);
  const multiPage = useMemo(() => new Set(cards.map((c) => c.pageId)).size > 1, [cards]);
  // The saved version the file card's thumbnail has (`thumbnailUrl`'s `v`): screen pictures follow it.
  const thumbVersion = file.data?.thumbnailUrl ? new URL(file.data.thumbnailUrl, "http://x").searchParams.get("v") : null;

  const open = (id?: NodeId) => void navigate({ to: "/files/$fileId", params: { fileId }, search: id ? { screen: id } : {} });
  const onCardClick = (e: MouseEvent, id: NodeId) => {
    if (e.shiftKey || e.metaKey || e.ctrlKey) setSelected((s) => (s.includes(id) ? s.filter((x) => x !== id) : [...s, id]));
    else setSelected([id]);
  };
  const onCardKey = (e: KeyboardEvent, id: NodeId) => {
    if (e.key === "Enter") open(id);
    else if (e.key === " ") {
      e.preventDefault();
      setSelected((s) => (s.includes(id) ? s.filter((x) => x !== id) : [...s, id]));
    } else if (e.key === "Escape") setSelected([]);
  };
  /** Attach the selected screens to the next AI prompt and open the file with the composer (P1.7.4b). */
  const addToSession = () => {
    if (!doc || !file.data) return;
    const s = useEditor.getState();
    // The editor keeps prompt attachments per project: switch first, or they'd be cleared on arrival.
    s.setFile(file.data.projectId, file.data.id);
    const ids = selected.filter((id) => doc.get(id));
    for (const id of ids) s.addChip({ kind: "screen", label: doc.get(id)!.name, nodeId: id });
    s.setRightTab("ai");
    useEditor.setState({ sessionOpen: true });
    toast({ tone: "success", title: ids.length === 1 ? `Added “${doc.get(ids[0]!)!.name}” to the next prompt` : `Added ${plural(ids.length, "screen")} to the next prompt` });
    open(ids[0]);
  };
  const doExport = async () => {
    if (!doc || exporting) return;
    setExporting(true);
    try {
      const jobs = selected.filter((id) => doc.get(id)).map((id) => ({ id, settings: doc.get(id)!.exports?.length ? doc.get(id)!.exports! : [DEFAULT_EXPORT] }));
      const count = await exportAndDownload(doc, jobs);
      toast({ tone: "success", title: `Exported ${plural(count, "file")}` });
    } catch (err) {
      toast({ tone: "danger", title: "Export failed", description: errorMessage(err) });
    } finally {
      setExporting(false);
    }
  };

  return (
    <div className="page screens-page" onClick={(e) => e.target === e.currentTarget && setSelected([])}>
      <nav className="breadcrumb" aria-label="Breadcrumb">
        {file.data ? (
          <>
            <Link to="/projects/$projectId" params={{ projectId: file.data.projectId }} className="breadcrumb__link u-truncate">
              {file.data.projectName}
            </Link>
            <IconChevronRight aria-hidden="true" />
            <Link to="/files/$fileId" params={{ fileId }} className="breadcrumb__link u-truncate" title={file.data.name}>
              {file.data.name}
            </Link>
          </>
        ) : file.isError ? (
          <span>File not found</span>
        ) : (
          <Skeleton width="var(--ui-size-180)" height="var(--ui-size-12)" />
        )}
      </nav>
      <PageHeader title="Screens">
        <Button variant="secondary" icon={<IconArrowUpRight />} disabled={file.isError} onClick={() => open()}>
          Open file
        </Button>
      </PageHeader>
      {cards.length ? (
        <div className="screens-toolbar">
          <Input type="search" icon={<IconSearch />} aria-label="Search screens" placeholder="Search screens" value={query} onChange={(e) => setQuery(e.target.value)} wrapperClassName="screens-toolbar__search" />
          <Select<ScreenGroupBy>
            ariaLabel="Group by"
            value={grouping}
            onChange={setGroupBy}
            options={[
              { value: "page", label: "Group by page" },
              { value: "device", label: "Group by device" },
              ...(hasSections ? [{ value: "section" as const, label: "Group by section" }] : []),
            ]}
          />
        </div>
      ) : null}

      {docQ.isPending ? (
        <div className="screens-grid" aria-busy="true">
          {[0, 1, 2, 3].map((i) => (
            <div key={i} className="screen-card" aria-hidden="true">
              <div className="screen-card__thumb">
                <Skeleton width="40%" height="70%" />
              </div>
              <div className="screen-card__text">
                <Skeleton width="50%" height="var(--ui-size-10)" />
                <Skeleton width="35%" height="var(--ui-size-8)" />
              </div>
            </div>
          ))}
        </div>
      ) : docQ.isError ? (
        <EmptyState title="Couldn't open this file" description={errorMessage(docQ.error)} action={<Button onClick={() => void docQ.refetch()}>Try again</Button>} />
      ) : cards.length === 0 ? (
        // Open file is already the page action: the empty state only explains (Q-04 §1).
        <CollectionEmpty>Screens are the top-level frames on a page. Open the file and press F to add one.</CollectionEmpty>
      ) : shown.length === 0 ? (
        <EmptyState title={`No screens match “${query.trim()}”`} action={<Button variant="secondary" onClick={() => setQuery("")}>Clear search</Button>} />
      ) : (
        groups.map((g) => (
          <section key={g.key} className="screens-group" aria-label={g.label}>
            <h2 className="screens-group__title">
              <span className="u-truncate">{g.label}</span>
              <span className="screens-group__count">{plural(g.cards.length, "screen")}</span>
            </h2>
            <div className="screens-grid" role="listbox" aria-multiselectable="true" aria-label={`${g.label} screens`}>
              {g.cards.map((c) => {
                const isSel = selected.includes(c.id);
                return (
                  <div
                    key={c.id}
                    role="option"
                    aria-selected={isSel}
                    tabIndex={0}
                    className="screen-card"
                    data-selected={isSel || undefined}
                    data-id={c.id}
                    onClick={(e) => onCardClick(e, c.id)}
                    onDoubleClick={() => open(c.id)}
                    onKeyDown={(e) => onCardKey(e, c.id)}
                  >
                    <Thumb card={c} fileId={fileId} version={thumbVersion} />
                    <div className="screen-card__text">
                      {isSel ? <IconSuccess className="screen-card__check" aria-hidden="true" /> : null}
                      <span className="screen-card__name u-truncate" title={c.name}>{c.name}</span>
                      <span className="screen-card__meta u-num">
                        {grouping !== "page" && multiPage ? `${c.pageName} · ` : ""}
                        {grouping !== "device" ? `${c.device[0]!.toUpperCase()}${c.device.slice(1)} · ` : ""}
                        {fmt(c.w)} × {fmt(c.h)}
                      </span>
                      {c.openComments ? (
                        <span className="screen-card__badge" title={plural(c.openComments, "open comment")}>
                          <IconComment />
                          {c.openComments}
                        </span>
                      ) : null}
                    </div>
                  </div>
                );
              })}
            </div>
          </section>
        ))
      )}

      {selected.length ? (
        <div className="selection-bar" role="toolbar" aria-label="Selected screens">
          <span className="selection-bar__count">{plural(selected.length, "screen")} selected</span>
          <div className="selection-bar__actions">
            {selected.length === 1 ? (
              <Button variant="ghost" size="sm" icon={<IconArrowUpRight />} onClick={() => open(selected[0])}>
                Open
              </Button>
            ) : null}
            <Button variant="ghost" size="sm" icon={<IconDownload />} loading={exporting} onClick={() => void doExport()}>
              Export
            </Button>
            <Button variant="ghost" size="sm" className="selection-bar__ai" icon={<IconSessions />} disabled={!file.data} onClick={addToSession}>
              Add to session
            </Button>
          </div>
          <IconButton size="sm" className="selection-bar__clear" icon={<IconClose />} label="Clear selection" onClick={() => setSelected([])} />
        </div>
      ) : null}
    </div>
  );
}
