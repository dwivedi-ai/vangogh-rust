import { Button, Spinner } from "@vangogh/ui";
import { IconClose } from "@vangogh/ui/icons";
import { useComposerDraft, type ComposerImage } from "./composerImages";

/** One row per image above the text. Uploading and failed rows share a height, so a
 * failure never moves the draft; Retry keeps the image's place and the text. */
export function ComposerAttachments({ images, textOnly }: { images: readonly ComposerImage[]; textOnly: boolean }) {
  if (!images.length) return null;
  const { remove, retry } = useComposerDraft.getState();
  return (
    <ul className="composer__attachments" aria-label="Attached images">
      {images.map((img) => {
        const state = img.failed ? "failed" : !img.hash ? "uploading" : textOnly ? "text-only" : "ready";
        return (
          <li key={img.key} className="composer__attachment" data-state={state} title={img.name}>
            <span className="composer__thumb" data-state={img.failed ? "failed" : img.hash ? "ready" : "uploading"}
              style={img.url ? { backgroundImage: `url(${img.url})` } : undefined} aria-hidden />
            <span className="u-truncate">{img.name}</span>
            <span className="composer__attachment-state">
              {state === "uploading" && <><Spinner label="Uploading" />Uploading…</>}
              {state === "failed" && "Failed"}
              {state === "text-only" && "Text only"}
            </span>
            {img.failed && img.file && (
              <Button size="sm" variant="secondary" aria-label={`Retry “${img.name}”`} onClick={() => retry(img.key)}>Retry</Button>
            )}
            <button type="button" className="composer__attachment-remove" aria-label={`Remove ${img.name}`} onClick={() => remove(img.key)}>
              <IconClose aria-hidden />
            </button>
          </li>
        );
      })}
    </ul>
  );
}
