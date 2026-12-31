import { IconPage } from "@vangogh/ui/icons";
import { memo, useState } from "react";

/**
 * A file's thumbnail: the server's rendering (`FileMeta.thumbnailUrl`: its first screen, fitted)
 * over the canvas, faded in once loaded. While it loads a quiet surface holds the same box; a file
 * with no rendering (empty: 204, the mock API, or a failed load) shows a file glyph instead.
 * Nothing here ever imitates a document.
 */
export const Thumbnail = memo(function Thumbnail({ src }: { src?: string | null }) {
  // Once an image has loaded, a new URL (the file was saved) replaces it in place: the old
  // picture stays until the new one is ready, with no placeholder flash.
  const [loaded, setLoaded] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const usable = !!src && failed !== src;
  const shown = usable && loaded;
  return (
    <div className="thumb" data-loaded={shown || undefined}>
      {!shown ? <span className="thumb__fallback" aria-hidden="true">{usable ? null : <IconPage />}</span> : null}
      {usable ? (
        <img
          className="thumb__img"
          src={src}
          alt=""
          draggable={false}
          loading="lazy"
          decoding="async"
          onLoad={() => setLoaded(true)}
          onError={() => setFailed(src)}
        />
      ) : null}
    </div>
  );
});
