import styles from "./ListRow.module.css";

export type ListRowProps = {
  className2?: string;
  default?: string;
  showIcon?: boolean;
  styles?: boolean;
  switch?: boolean;
  showIcon2?: boolean;
  className?: string;
};

export function ListRow({ className2 = "", default: default_ = "Row", showIcon = false, styles: styles_ = true, switch: switch_ = false, showIcon2 = false, className }: ListRowProps) {
  return (
    <div className={[styles.listRow, className].filter(Boolean).join(" ")}>
      <p className={styles.label}>{default_}</p>
      {switch_ && (
        <div className={styles.toggle} />
      )}
      {styles_ && (
        <div className={styles.badge} />
      )}
    </div>
  );
}
