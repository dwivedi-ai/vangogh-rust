import { Button } from "@vangogh/ui";
import { IconReset, IconWarning } from "@vangogh/ui/icons";
import { Component, type ErrorInfo, type ReactNode } from "react";

/*
 * Render failures never make part of the app vanish silently (TODO P2.2.5): a boundary shows
 * what broke, with Try again (re-renders the part) and Reload, and logs the error with its
 * component stack. Wrap panels and sections; the router has a page-level fallback too.
 */

/** Errors caught so far (newest last; capped), for debugging from the console: `__vangoghErrors`. */
export const caughtErrors: { where: string; message: string; stack?: string; at: string }[] = [];

function reportRenderError(where: string, error: unknown, componentStack?: string | null) {
  const message = error instanceof Error ? error.message : String(error);
  caughtErrors.push({ where, message, stack: componentStack ?? (error instanceof Error ? error.stack : undefined), at: new Date().toISOString() });
  if (caughtErrors.length > 20) caughtErrors.shift();
  (globalThis as { __vangoghErrors?: typeof caughtErrors }).__vangoghErrors = caughtErrors;
  console.error(`[vangogh] ${where} failed to render:`, error, componentStack ?? "");
}

interface Props {
  /** What this part is called in the message ("Sessions", "Layers", "Design panel"). */
  label: string;
  children: ReactNode;
  /** Rendering the same children again after these change resets the error (e.g. the file id). */
  resetKeys?: readonly unknown[];
  className?: string;
}

interface State {
  error: Error | null;
  keys: readonly unknown[] | undefined;
}

export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null, keys: this.props.resetKeys };

  static getDerivedStateFromError(error: unknown): Partial<State> {
    return { error: error instanceof Error ? error : new Error(String(error)) };
  }

  static getDerivedStateFromProps(props: Props, state: State): Partial<State> | null {
    const a = props.resetKeys ?? [];
    const b = state.keys ?? [];
    if (a.length !== b.length || a.some((k, i) => !Object.is(k, b[i]))) return { keys: props.resetKeys, error: null };
    return null;
  }

  componentDidCatch(error: unknown, info: ErrorInfo) {
    reportRenderError(this.props.label, error, info.componentStack);
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    return <RenderError label={this.props.label} error={error} onRetry={() => this.setState({ error: null })} className={this.props.className} />;
  }
}

function RenderError({ label, error, onRetry, className }: { label: string; error: Error; onRetry?: () => void; className?: string }) {
  return (
    <div className={`render-error${className ? ` ${className}` : ""}`} role="alert">
      <IconWarning className="render-error__icon" />
      <p className="render-error__title">Couldn't show {label}</p>
      <p className="render-error__msg u-mono" title={error.message}>
        {error.message || "Unknown error"}
      </p>
      <div className="render-error__actions">
        {onRetry ? (
          <Button size="sm" icon={<IconReset />} onClick={onRetry}>
            Try again
          </Button>
        ) : null}
        <Button size="sm" variant="ghost" onClick={() => location.reload()}>
          Reload
        </Button>
      </div>
    </div>
  );
}
