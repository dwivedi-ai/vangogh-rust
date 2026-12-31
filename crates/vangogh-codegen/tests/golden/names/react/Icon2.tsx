import styles from "./Icon2.module.css";

export type Icon2Props = {
  className?: string;
};

export function Icon2({ className }: Icon2Props) {
  return (
    <div className={[styles.icon, className].filter(Boolean).join(" ")} />
  );
}
