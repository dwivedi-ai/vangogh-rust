import { Button, Dialog, DialogContent, Field } from "@vangogh/ui";
import { IconFindFolder, IconImportFile, IconUploadImage } from "@vangogh/ui/icons";
import { useEffect, useId, useRef, useState } from "react";
import type { ProjectAsset } from "../api";
import { projectAssetUrl } from "../api/assets";
import { errorMessage, useAssetOriginal } from "../api/queries";

export const imageTypes = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/** The candidate stays in browser memory until the designer confirms. */
function Candidate({ file, ready, failed }: { file: File; ready: () => void; failed: () => void }) {
  const [url, setUrl] = useState("");
  useEffect(() => {
    const local = URL.createObjectURL(file);
    setUrl(local);
    return () => URL.revokeObjectURL(local);
  }, [file]);
  return url ? <img src={url} alt="Replacement preview" onLoad={ready} onError={failed} /> : null;
}

export function AssetOriginal({ projectId, asset, close }: { projectId: string; asset: ProjectAsset; close: () => void }) {
  const id = useId();
  const locate = asset.missing;
  const save = useAssetOriginal(projectId, asset, locate ? "locate" : "replace");
  const [file, setFile] = useState<File>();
  const [ready, setReady] = useState(false);
  const [error, setError] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const choose = (next?: File) => {
    save.reset();
    setError("");
    setReady(false);
    setFile(undefined);
    if (!next) return;
    if (next.size > 32 * 1024 * 1024) return setError("Choose a file up to 32 MiB.");
    if (!locate && next.type && !imageTypes.includes(next.type)) return setError("Choose a PNG, JPEG, GIF or WebP image.");
    setReady(locate);
    setFile(next);
  };
  const failure = error || (save.error ? errorMessage(save.error) : "");
  return (
    <Dialog open onOpenChange={(open) => { if (!open && !save.isPending) close(); }}>
      <DialogContent title={locate ? "Locate original" : "Replace original"} icon={locate ? <IconFindFolder /> : <IconUploadImage />} width="large"
        description={`${asset.path} · Revision ${asset.hash.slice(0, 12)}`}
        footer={<>
          <Button variant="ghost" disabled={save.isPending} onClick={close}>Cancel</Button>
          <Button variant="primary" disabled={!ready || !file || !!error} loading={save.isPending}
            onClick={() => file && save.mutate(file, { onSuccess: close })}>{locate ? "Restore copy" : "Replace original"}</Button>
        </>}>
        {!locate && <div className="asset-compare">
          <figure><figcaption>Current</figcaption>
            <div className="asset-compare__well"><img src={projectAssetUrl(projectId, asset.id, asset.hash)} alt="Current original" /></div>
          </figure>
          <figure><figcaption>Replacement</figcaption>
            <div className="asset-compare__well">
              {file && <Candidate file={file} ready={() => setReady(true)} failed={() => setError("Could not preview this image.")} />}
            </div>
          </figure>
        </div>}
        <Field label={locate ? "Original file" : "Replacement image"} htmlFor={id} error={failure || null}>
          <input ref={input} id={id} type="file" hidden accept={locate ? undefined : imageTypes.join(",")} disabled={save.isPending}
            onChange={(e) => { choose(e.target.files?.[0]); e.target.value = ""; }} />
          <button type="button" className="file-drop" data-filled={file ? true : undefined} disabled={save.isPending} onClick={() => input.current?.click()}>
            <IconImportFile aria-hidden="true" />
            <span className="u-truncate">{file ? file.name : locate ? "Choose an exact copy…" : "Choose an image…"}</span>
          </button>
        </Field>
        <p className="u-muted">{locate
          ? "vanGogh checks the revision before restoring the file."
          : `This replaces ${asset.path}. Existing fills and historical designs keep their pinned revisions.`}</p>
      </DialogContent>
    </Dialog>
  );
}
