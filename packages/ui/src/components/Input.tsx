import { forwardRef, type InputHTMLAttributes, type ReactNode } from "react";

export interface InputProps extends Omit<InputHTMLAttributes<HTMLInputElement>, "size"> {
  icon?: ReactNode;
  trailing?: ReactNode;
  size?: "md" | "lg";
  invalid?: boolean;
  wrapperClassName?: string;
}

export const Input = forwardRef<HTMLInputElement, InputProps>(function Input(
  { icon, trailing, size = "md", invalid, wrapperClassName, ...rest },
  ref,
) {
  return (
    <div className={["bui-input", wrapperClassName].filter(Boolean).join(" ")} data-size={size} data-invalid={invalid || undefined}>
      {icon}
      <input ref={ref} aria-invalid={invalid || undefined} {...rest} />
      {trailing}
    </div>
  );
});

export interface FieldProps {
  label: string;
  htmlFor?: string;
  error?: string | null;
  children: ReactNode;
}

export function Field({ label, htmlFor, error, children }: FieldProps) {
  return (
    <div className="bui-field">
      <label className="bui-field__label" htmlFor={htmlFor}>
        {label}
      </label>
      {children}
      {error ? (
        <span className="bui-field__error" role="alert">
          {error}
        </span>
      ) : null}
    </div>
  );
}
