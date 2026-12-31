import { Card as LinkedCard } from "@/ui/card";
import { Icon } from "@/ui/icon";
import { Icon2 } from "./Icon2";
import { ListRow } from "./ListRow";
import styles from "./Card.module.css";

export default function Card() {
  return (
    <div className={styles.card}>
      <ListRow className={styles.listRow} className2="wide" default="Wi-Fi" showIcon styles={false} switch showIcon2={false} />
      <LinkedCard className={styles.card2} />
      <Icon className={styles.icon} />
      <Icon2 className={styles.icon2} />
      <div className={styles.controls}>
        <div className={styles.switch} role="switch" aria-checked="false" tabIndex={0} aria-label="A switch" />
        <div className={styles.checkbox} role="checkbox" aria-checked="false" tabIndex={0} aria-label="A checkbox" />
        <div className={styles.radio} role="radio" aria-checked="false" tabIndex={0} aria-label="A radio" />
        <div className={styles.tab} role="tab" aria-selected="false" tabIndex={0} aria-label="A tab" />
        <div className={styles.menuItem} role="menuitem" tabIndex={-1} aria-label="A menuItem" />
        <div className={styles.slider} role="slider" aria-valuenow={0} tabIndex={0} aria-label="A slider" />
        <div className={styles.dialog} role="dialog" aria-label="A dialog" />
        <div className={styles.presentation} aria-hidden="true" />
      </div>
    </div>
  );
}
