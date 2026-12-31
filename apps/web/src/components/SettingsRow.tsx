import type { ReactNode } from "react";

/** One labelled setting (Settings, Project ▸ Settings): label and description left, the control right. */
export function SettingsRow({ label, desc, children }: { label: string; desc?: ReactNode; children?: ReactNode }) {
  return (
    <div className="set-row">
      <div className="set-row__text">
        <div className="set-row__label">{label}</div>
        {desc ? <div className="set-row__desc">{desc}</div> : null}
      </div>
      <div className="set-row__control">{children}</div>
    </div>
  );
}

/**
 * A group of settings under a 16 px heading (S-13b). `hideTitle` keeps the name for assistive
 * technology where the section title already says it; `aside` sits at the heading's end (a total).
 */
export function SettingsGroup({ title, hideTitle, aside, children }: { title: string; hideTitle?: boolean; aside?: ReactNode; children: ReactNode }) {
  return (
    <section className="set-group" aria-label={title}>
      {hideTitle ? null : (
        <h3 className="set-group__title">
          <span>{title}</span>
          {aside ? <span className="set-group__aside">{aside}</span> : null}
        </h3>
      )}
      <div className="set-group__body">{children}</div>
    </section>
  );
}
