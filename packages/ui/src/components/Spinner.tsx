import type { CSSProperties } from "react";

export const Spinner = ({ label = "Loading" }: { label?: string }) => <span className="bui-spinner" role="status" aria-label={label} />;

export interface SkeletonProps {
  width?: CSSProperties["width"];
  height?: CSSProperties["height"];
  radius?: CSSProperties["borderRadius"];
  className?: string;
}

export const Skeleton = ({ width = "100%", height = "var(--ui-size-12)", radius, className }: SkeletonProps) => (
  <span className={["bui-skeleton", className].filter(Boolean).join(" ")} style={{ display: "block", width, height, borderRadius: radius }} aria-hidden="true" />
);
