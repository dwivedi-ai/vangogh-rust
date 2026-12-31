import { useEffect, useState } from "react";
import { Button, IconButton, Input, Select, Skeleton, Tooltip } from "@vangogh/ui";
import { CollectionEmpty } from "./CollectionEmpty";
import { IconAddImage, IconChevronDown, IconChevronRight, IconFindFolder, IconHistory, IconImageUnavailable, IconLayers, IconPage, IconPencil, IconRefresh, IconSearch, IconUploadImage } from "@vangogh/ui/icons";
import type { AssetHistory, ProjectAsset } from "../api";
import { imageAssetUrl, projectAssetUrl } from "../api/assets";
import { errorMessage, useAssetActions, useAssetText, useProjectAssets } from "../api/queries";
import { MetadataEditor } from "./AssetCredit";
import { elementLink } from "../editor/clipboard/links";
import { pickFiles } from "../lib/files";
import { AssetOriginal, imageTypes } from "./AssetOriginal";

const isHash = (hash: string) => /^[a-f0-9]{64}$/.test(hash);

const referenceNames: Record<string, string> = {
  versions: "Version snapshots", trash: "Trash", drafts: "Saved proposals", libraries: "Library revisions",
  recovery: "Recovery copies", runs: "Run and undo logs", oplog: "Edit logs and base files", history: "Activity logs",
  memory: "Decisions", "brief.md": "Project brief", research: "Research", comments: "Comments", sessions: "Conversations",
};

function SavedReferences({ groups, incomplete }: AssetHistory) {
  return (
    <section aria-label="Saved references">
      <strong>Saved references</strong>
      {incomplete.length > 0 && <p role="alert">Partial scan. Could not finish checking {incomplete.map(k => referenceNames[k] ?? k).join(", ")}.</p>}
      {groups.length ? <>
        <p className="u-muted">Each record counts once, including mentions in text. A saved reference can remain after a layer is removed.</p>
        {groups.map(({ kind, count, examples }) => (
          <details key={kind}>
            <summary>{referenceNames[kind] ?? kind} · {count}</summary>
            <ul>
              {examples.map((name, i) => <li key={i} className="u-mono">{name}</li>)}
              {count > examples.length && <li>{count - examples.length} more</li>}
            </ul>
          </details>
        ))}
      </> : !incomplete.length && <p>No saved references found.</p>}
    </section>
  );
}

function TextPreview({ project, id, hash }: { project: string; id: string; hash: string }) {
  const preview = useAssetText(project, id, hash);
  return <>
    <Button size="sm" icon={<IconPage />} loading={preview.isPending} onClick={() => preview.isSuccess ? preview.reset() : preview.mutate()}>
      {preview.isSuccess ? "Close preview" : "Preview text"}
    </Button>
    {preview.error && <p role="alert" className="asset-row__wide">{errorMessage(preview.error)}</p>}
    {preview.isSuccess && <pre className="guidance-text asset-row__wide">{preview.data || "Empty file"}</pre>}
  </>;
}

function RevisionActions({ projectId, asset, hash, busy, edit, replace, restore }: {
  projectId: string; asset: ProjectAsset; hash: string; busy: boolean; edit: () => void; replace: () => void; restore: () => void;
}) {
  const { usage, reveal } = useAssetActions(projectId, asset.id, hash);
  const current = hash === asset.hash;
  const result = usage.data;
  const mime = (current ? asset : asset.history?.[hash])?.mime;
  return <>
    <div className="asset-row__actions">
      {current && asset.missing && <>
        <Button size="sm" icon={<IconHistory />} disabled={busy} onClick={restore}>Restore original</Button>
        <Button size="sm" icon={<IconFindFolder />} disabled={busy} onClick={replace}>Locate original…</Button>
      </>}
      {current && <Button size="sm" icon={<IconPencil />} disabled={busy} onClick={edit}>Edit details</Button>}
      {current && !asset.missing && imageTypes.includes(asset.mime) &&
        <Button size="sm" icon={<IconUploadImage />} disabled={busy} onClick={replace}>Replace original…</Button>}
      {current && !asset.missing && <Button size="sm" icon={<IconFindFolder />} disabled={busy} loading={reveal.isPending}
        onClick={() => reveal.mutate()}>Reveal in folder</Button>}
      <Tooltip content="Layers using this exact image in active project files, including identical copies. Also checks saved proposals, library revisions, versions and Trash.">
        <Button size="sm" icon={<IconLayers />} loading={usage.isPending} onClick={() => usage.mutate()}>Find layers</Button>
      </Tooltip>
      {(mime === "text/plain" || mime === "text/markdown") && <TextPreview project={projectId} id={asset.id} hash={hash} />}
    </div>
    {reveal.error && <p role="alert">{errorMessage(reveal.error)}</p>}
    {usage.error && <p role="alert">{errorMessage(usage.error)}</p>}
    {result && (result.hash !== hash || result.scope !== "activeDocuments" ? (
      <p role="alert">Could not verify the scan for this revision. Try again.</p>
    ) : (
      <div className="act-detail">
        <p role="status">{result.uses.length ? `${result.uses.length} matching layer${result.uses.length === 1 ? "" : "s"}` : "No matching layers"}
          {" · "}{result.scanned} {result.scanned === 1 ? "file" : "files"} checked{result.skipped > 0 && ` · ${result.skipped} skipped`}</p>
        {result.uses.length > 0 && <ul aria-label="Matching layers">
          {result.uses.map(({ fileId, fileName, nodeId, nodeName }) => (
            <li key={fileId + ":" + nodeId}>
              <a className="act-link" href={elementLink(fileId, nodeId)} target="_blank" rel="noopener noreferrer">
                {fileName} · {nodeName || "Unnamed layer"} <span className="u-mono">{nodeId}</span>
              </a>
            </li>
          ))}
        </ul>}
        {result.history && <SavedReferences {...result.history} />}
      </div>
    ))}
  </>;
}

/** How the revision arrived, as a label: "import" → "Imported". */
const originLabel = (origin: string) => ({ import: "Imported", imported: "Imported", generated: "Generated", upload: "Uploaded", paste: "Pasted" } as Record<string, string>)[origin]
  ?? (/^https?:\/\//i.test(origin) ? origin : origin.charAt(0).toUpperCase() + origin.slice(1)); // a source URL stays verbatim (inert text)

/** "image/png" → "PNG", "text/markdown" → "Markdown". */
const formatName = (mime: string) => ({ "text/markdown": "Markdown", "text/plain": "Text", "image/svg+xml": "SVG" } as Record<string, string>)[mime]
  ?? (mime.split("/")[1] ?? mime).toUpperCase();

/**
 * One asset (Q-04 829:1, 887:1): a 72 px row that is one disclosure target — the native preview in a
 * 64 × 56 well, the filename over its format (or the missing-original error), dimensions and size in
 * their own tracks, and a chevron. Opened, the source, revision and actions align on the filename.
 */
function AssetRow({ projectId, asset, fileId, restore, edit, replace, busy, pin }: {
  projectId: string; asset: ProjectAsset; fileId?: string; pin?: string;
  restore: () => void; edit: () => void; replace: () => void; busy: boolean;
}) {
  const [revision, setRevision] = useState(pin);
  const [failed, setFailed] = useState<string>();
  // A missing original opens with its recovery actions in view.
  const [open, setOpen] = useState(!!pin || asset.missing);
  useEffect(() => { if (asset.missing) setOpen(true); }, [asset.missing]);
  const revisions = asset.revisions.filter(isHash);
  const hash = revision && revisions.includes(revision) ? revision : asset.hash;
  const current = hash === asset.hash;
  const details = current ? asset : asset.history?.[hash];
  const preview = imageTypes.includes(details?.mime ?? asset.mime) && isHash(hash);
  const detailsId = `asset-${asset.id}-details`;
  const missing = asset.missing && current;
  return (
    <li className="asset-row" data-open={open || undefined}>
      <button type="button" className="asset-row__main" aria-expanded={open} aria-controls={detailsId} onClick={() => setOpen((o) => !o)}>
        <span className="asset-row__preview" aria-hidden="true">
          {preview && failed !== hash ? <img src={fileId ? imageAssetUrl(fileId, null, hash) : projectAssetUrl(projectId, asset.id, hash)}
            alt="" loading="lazy" draggable={false} onLoad={() => setFailed(undefined)} onError={() => setFailed(hash)} /> : <IconImageUnavailable />}
        </span>
        <span className="asset-row__text">
          <span className="asset-row__name u-truncate" title={asset.path}>{asset.path}</span>
          {missing ? <span className="asset-row__sub" data-tone="danger">Original missing from the project folder</span>
            : <span className="asset-row__sub">{!current && "Earlier revision · "}{details ? formatName(details.mime) : "Format unknown"}</span>}
        </span>
        <span className="asset-row__stats">
          <span className="asset-row__dims u-num">{details?.width && details.height ? `${details.width} × ${details.height}` : null}</span>
          <span className="asset-row__bytes u-num">{details ? `${details.bytes.toLocaleString()} bytes` : null}</span>
        </span>
        <span className="asset-row__chevron" aria-hidden="true">{open ? <IconChevronDown /> : <IconChevronRight />}</span>
      </button>
      {open && <div className="asset-row__details" id={detailsId}>
        {failed === hash && <p role="alert" className="asset-row__wide">Preview unavailable. Check the retained revision in the project backup.</p>}
        <div className="asset-row__source">
          <p><strong>{details ? originLabel(details.origin) : "Source and date unknown"}</strong>
            {details ? <span>{new Date(details.retrievedAt).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" })}</span> : null}</p>
          {revisions.length > 1 && <Select<string> ariaLabel="Preview revision" className="asset-row__revision" value={hash} onChange={setRevision}
            options={revisions.map((h) => ({ value: h, label: `${h.slice(0, 12)}${h === asset.hash ? " · Current" : ""}` }))} />}
        </div>
        <p className="asset-row__meta"><span>Attribution {details?.attribution ?? "unknown"}</span><span>License {details?.license ?? "unknown"}</span></p>
        <p className="asset-row__ref">asset:{asset.id}@{hash}</p>
        {isHash(hash) ? (
          <RevisionActions key={hash} projectId={projectId} asset={asset} hash={hash} busy={busy} edit={edit} replace={replace} restore={restore} />
        ) : missing ? <div className="asset-row__actions">
          <Button size="sm" icon={<IconHistory />} disabled={busy} onClick={restore}>Restore original</Button>
          <Button size="sm" icon={<IconFindFolder />} disabled={busy} onClick={replace}>Locate original…</Button>
        </div> : null}
      </div>}
    </li>
  );
}

export function ProjectAssets({ projectId, fileId, initialFilter = "", readOnly: projectReadOnly = false }: {
  projectId: string; fileId?: string; initialFilter?: string; readOnly?: boolean;
}) {
  const [filter, setFilter] = useState(initialFilter);
  const [editing, setEditing] = useState<ProjectAsset | null>(null);
  const [original, setOriginal] = useState<ProjectAsset | null>(null);
  const [visible, setVisible] = useState(50);
  const [dragging, setDragging] = useState(false);
  const [warning, setWarning] = useState("");
  const { list, change } = useProjectAssets(projectId);
  const readOnly = projectReadOnly || !!list.data?.recordedOnly;
  const q = filter.trim().toLowerCase();
  const ref = /^asset:([a-z0-9]{26})@([a-f0-9]{64})$/.exec(q);
  const pin = ref?.[2] ?? (isHash(q) ? q : undefined);
  const matches = list.data?.assets.filter((item) => pin
    ? (!ref || item.id.toLowerCase() === ref[1]) && item.revisions.includes(pin)
    : item.path.toLowerCase().includes(q) || item.id.toLowerCase() === q);

  function importImage(files: File[]) {
    if (readOnly || !files.length) return;
    if (change.isPending) return setWarning("Import in progress. Try dropping the image again when it finishes.");
    if (files.length > 1) return setWarning("Choose one image at a time.");
    const file = files[0]!;
    if (file.type && !imageTypes.includes(file.type)) return setWarning("Choose a PNG, JPEG, GIF or WebP image.");
    if (file.size > 32 * 1024 * 1024) return setWarning("Choose an image up to 32 MiB.");
    setWarning("");
    change.mutate(file, { onSuccess: () => setFilter("") });
  }

  return (
    <>
      {editing && !readOnly && <MetadataEditor projectId={projectId} asset={editing} close={() => setEditing(null)} />}
      {original && !readOnly && <AssetOriginal projectId={projectId} asset={original} close={() => setOriginal(null)} />}
      <section className="act project-assets" aria-label="Project assets" data-dragging={dragging || undefined}
        tabIndex={0}
        onPaste={(e) => {
          const files = [...e.clipboardData.files];
          if (!files.length) return;
          e.preventDefault();
          importImage(files);
        }}
        onDragOver={(e) => {
          if (!e.dataTransfer.types.includes("Files")) return;
          e.preventDefault();
          e.dataTransfer.dropEffect = readOnly || change.isPending ? "none" : "copy";
          setDragging(!readOnly && !change.isPending);
        }}
        onDragLeave={(e) => {
          if (!(e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget))) setDragging(false);
        }}
        onDrop={(e) => {
          e.preventDefault();
          setDragging(false);
          importImage([...e.dataTransfer.files]);
        }}>
        <div className="act__bar">
          <Input icon={<IconSearch />} type="search" aria-label="Search assets" placeholder="Search assets" value={filter} wrapperClassName="asset-search"
            onChange={(e) => { setFilter(e.target.value); setVisible(50); }} />
          <span className="act__sp" />
          <IconButton size="sm" icon={<IconRefresh />} disabled={list.isFetching} onClick={() => void list.refetch()}
            label={list.isFetching ? "Refreshing assets" : "Refresh after editing the assets folder"} />
          {!readOnly && <Button variant="primary" size="sm" icon={<IconAddImage />} disabled={change.isPending} onClick={async () => {
            importImage(await pickFiles(imageTypes.join(","), false));
          }}>Import image</Button>}
        </div>
        {readOnly && <p className="asset-note" role="status">Assets are read-only. Showing the last recorded revisions. Restore write access and refresh.</p>}
        {warning && <p role="alert">{warning}</p>}
        {change.isPending && <p role="status">{typeof change.variables === "string" ? "Restoring original…" : "Importing image…"}</p>}
        {list.isPending && <Skeleton width="100%" height="var(--ui-size-64)" />}
        {(list.error || change.error) && <p role="alert">{errorMessage(list.error ?? change.error)}</p>}
        {!!list.data?.skipped && <p role="status">Skipped {list.data.skipped} entries while reading assets.</p>}
        {matches && (matches.length ? (
          <ul className="asset-list">
            {matches.slice(0, visible).map((asset) => <AssetRow key={asset.id + ":" + asset.hash + ":" + pin}
              projectId={projectId} asset={asset} fileId={fileId} pin={pin} busy={readOnly || change.isPending}
              edit={() => setEditing(asset)} replace={() => setOriginal(asset)} restore={() => change.mutate(asset.id)} />)}
            {visible < matches.length && <li className="asset-list__more"><Button size="sm" onClick={() => setVisible(visible + 50)}>More assets ({matches.length - visible})</Button></li>}
          </ul>
        ) : filter ? (
          <div className="set-empty">
            <p>No assets match “{filter.trim()}”.</p>
            <Button variant="secondary" onClick={() => setFilter("")}>Clear search</Button>
          </div>
        ) : (
          <CollectionEmpty>{readOnly ? "This project has no assets." : "Import an image, or drop or paste one here."}</CollectionEmpty>
        ))}
      </section>
    </>
  );
}
