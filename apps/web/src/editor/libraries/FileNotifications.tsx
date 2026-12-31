import { IconButton, Popover, PopoverContent, PopoverTrigger } from "@vangogh/ui";
import { IconLibraryBook, IconNotifications } from "@vangogh/ui/icons";
import { useState } from "react";
import { useLibrariesModal } from "./state";
import type { LibraryStatus } from "./status";

/*
 * File notifications (Figma's navigation bar, at its foot; § 8: library updates go here, not to
 * toasts): a bell with a quiet dot while something waits, and a short list — each row opens
 * where it is handled. Nothing pops up by itself.
 */

export function FileNotifications({ status }: { status: LibraryStatus }) {
  const [open, setOpen] = useState(false);
  const show = useLibrariesModal((s) => s.show);
  const rows = [
    ...status.updates
      .map((l) => ({ l, n: l.items.filter((i) => i.change === "changed").length }))
      .filter(({ n }) => n > 0)
      .map(({ l, n }) => ({
        key: `u:${l.file}`,
        title: `${l.fileName} has ${n} update${n === 1 ? "" : "s"}`,
        detail: `Version ${l.version} · review in Libraries ▸ Updates`,
        go: () => show("updates"),
      })),
    ...(status.unpublished
      ? [
          {
            key: "publish",
            title: `${status.unpublished} unpublished change${status.unpublished === 1 ? "" : "s"} in this file's library`,
            detail: "Publish them from Libraries ▸ This file",
            go: () => show("libraries"),
          },
        ]
      : []),
  ];
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <IconButton label="File notifications" icon={<IconNotifications />} size="lg" active={open} tooltipSide="right" />
      </PopoverTrigger>
      {rows.length ? <span className="rail__badge rail__badge--info" aria-hidden="true" /> : null}
      <PopoverContent side="right" align="end" className="file-notes" aria-label="File notifications">
        <h3 className="file-notes__title">Notifications</h3>
        {rows.length ? (
          <ul>
            {rows.map((r) => (
              <li key={r.key}>
                <button
                  type="button"
                  className="file-notes__row"
                  onClick={() => {
                    setOpen(false);
                    r.go();
                  }}
                >
                  <IconLibraryBook aria-hidden />
                  <span>
                    <span className="file-notes__row-title">{r.title}</span>
                    <span className="file-notes__row-detail">{r.detail}</span>
                  </span>
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <p className="file-notes__empty">Nothing new for this file.</p>
        )}
      </PopoverContent>
    </Popover>
  );
}
