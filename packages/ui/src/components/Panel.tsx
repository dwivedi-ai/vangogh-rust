import { IconChevronDown } from "../icons";
import { useState, type ReactNode } from "react";

export const PanelHeader = ({ title, actions, children }: { title: ReactNode; actions?: ReactNode; children?: ReactNode }) => (
  <div className="bui-panel-header">
    <span className="bui-panel-header__title">{title}</span>
    {children}
    {actions}
  </div>
);

export interface SectionProps {
  title: string;
  actions?: ReactNode;
  collapsible?: boolean;
  defaultCollapsed?: boolean;
  children?: ReactNode;
}

export function Section({ title, actions, collapsible, defaultCollapsed, children }: SectionProps) {
  const [collapsed, setCollapsed] = useState(!!defaultCollapsed);
  const hasBody = children !== undefined && children !== null && children !== false;
  return (
    <section className="bui-section" data-collapsed={collapsed || undefined} data-empty={!hasBody || undefined} aria-label={title}>
      <div className="bui-section__head">
        {collapsible ? (
          <button type="button" className="bui-section__toggle" aria-expanded={!collapsed} onClick={() => setCollapsed((c) => !c)}>
            <IconChevronDown />
            {title}
          </button>
        ) : (
          <span className="bui-section__title">{title}</span>
        )}
        {actions}
      </div>
      {hasBody && !collapsed ? children : null}
    </section>
  );
}
