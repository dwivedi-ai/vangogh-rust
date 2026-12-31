import type { ReactElement, SVGProps } from "react";

/**
 * One drawn path of an I-01 master, in its 24 × 24 coordinates: the centre-line `d`, and how it
 * paints — stroked (no flag), or solid with the nonzero (1) or even-odd (2) fill rule.
 */
export type IconPart = readonly [d: string, fill?: 1 | 2];

/** Lucide-compatible props, so an I-01 icon can replace a lucide-react import as is. */
export interface IconProps extends SVGProps<SVGSVGElement> {
  /** Box size. Omitted, the box comes from CSS: the container's rule or the `--ui-icon` role. */
  size?: number | string;
  /** Stroke in master units (24 = the box). Omitted: the I-01 optical weight for `size`, else 2. */
  strokeWidth?: number | string;
  /** Keep the stroke `strokeWidth` px wide at any numeric `size` (lucide's option). */
  absoluteStrokeWidth?: boolean;
  /** Paint for strokes and solids; defaults to the text colour (`currentColor`). */
  color?: string;
}

export interface VgIcon {
  (props: IconProps): ReactElement;
  displayName: string;
  /** The master's name in Atelier without `Icon/`, e.g. `move/filled`. */
  iconName: string;
}

/** I-01 §3 optical sizes: rendered box px → stroke in the 24-unit viewBox. */
const OPTICAL: Readonly<Record<number, number>> = { 14: 2.14, 20: 1.8, 24: 1.75 };

function opticalStrokeWidth(size: number): number {
  return OPTICAL[size] ?? 2;
}

function a11yProps(props: object): boolean {
  return Object.keys(props).some((key) => key.startsWith("aria-") || key === "role" || key === "title");
}

const pascal = (name: string) => name.split(/[-/]/).map((w) => w.charAt(0).toUpperCase() + w.slice(1)).join("");

/** An icon component for one master. Used by the generated `glyphs.ts`. */
export function createIcon(name: string, parts: readonly IconPart[]): VgIcon {
  const slug = name.replace(/\//g, "-");
  const Icon = ({
    size,
    width,
    height,
    strokeWidth,
    absoluteStrokeWidth,
    color,
    className,
    children,
    ...rest
  }: IconProps) => {
    const paint = color ?? "currentColor";
    const numeric = size === undefined || size === "" ? NaN : Number(size);
    const base = strokeWidth ?? (Number.isFinite(numeric) ? opticalStrokeWidth(numeric) : 2);
    const stroke = absoluteStrokeWidth && numeric > 0 ? (Number(base) * 24) / numeric : base;
    const hidden = !children && !a11yProps(rest);
    // A CSS-sized box takes its weight from icons.css; an explicit strokeWidth still wins there.
    const style = strokeWidth !== undefined && !Number.isFinite(numeric) ? { strokeWidth: stroke, ...rest.style } : rest.style;
    return (
      <svg
        xmlns="http://www.w3.org/2000/svg"
        width={width ?? size}
        height={height ?? size}
        viewBox="0 0 24 24"
        fill="none"
        stroke={paint}
        strokeWidth={stroke}
        strokeLinecap="round"
        strokeLinejoin="round"
        className={className ? `vg-icon vg-icon-${slug} ${className}` : `vg-icon vg-icon-${slug}`}
        aria-hidden={hidden ? true : undefined}
        focusable="false"
        {...rest}
        style={style}
      >
        {parts.map(([d, fill], i) =>
          fill ? (
            <path key={i} d={d} fill={paint} stroke="none" fillRule={fill === 2 ? "evenodd" : undefined} />
          ) : (
            <path key={i} d={d} />
          ),
        )}
        {children}
      </svg>
    );
  };
  return Object.assign(Icon, { displayName: `Icon${pascal(name)}`, iconName: name });
}
