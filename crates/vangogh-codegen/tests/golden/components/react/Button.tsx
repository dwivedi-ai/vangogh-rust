import styles from "./Button.module.css";

/** The one button: primary for the main action. */
export type ButtonProps = {
  label?: string;
  showIcon?: boolean;
  variant?: "primary" | "secondary";
  className?: string;
};

export function Button({ label = "Button", showIcon = false, variant = "primary", className }: ButtonProps) {
  if (variant === "secondary") {
    return (
      <div className={[styles.variantSecondary, className].filter(Boolean).join(" ")}>
        {showIcon && (
          <div className={styles.icon2} />
        )}
        <p className={styles.label2}>{label}</p>
      </div>
    );
  }
  return (
    <div className={[styles.variantPrimary, className].filter(Boolean).join(" ")}>
      {showIcon && (
        <div className={styles.icon} />
      )}
      <p className={styles.label}>{label}</p>
    </div>
  );
}
