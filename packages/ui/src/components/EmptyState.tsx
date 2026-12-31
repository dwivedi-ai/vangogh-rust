import type { ReactNode } from "react";

export interface EmptyStateProps {
  icon?: ReactNode;
  title: string;
  description?: ReactNode;
  action?: ReactNode;
  className?: string;
}

export const EmptyState = ({ icon, title, description, action, className }: EmptyStateProps) => (
  <div className={["bui-empty", className].filter(Boolean).join(" ")}>
    {icon ? <div className="bui-empty__icon">{icon}</div> : null}
    <div className="bui-empty__title">{title}</div>
    {description ? <div className="bui-empty__desc">{description}</div> : null}
    {action ? <div className="bui-empty__action">{action}</div> : null}
  </div>
);
