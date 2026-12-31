import styles from "./Constraints.module.css";

export default function Constraints() {
  return (
    <div className={styles.constraints}>
      <div className={styles.topLeft} />
      <div className={styles.bottomRight} />
      <div className={styles.centered} />
      <div className={styles.stretched} />
      <div className={styles.scaled} />
      <div className={styles.bottomBand} />
      <div className={styles.borderedStack}>
        <div className={styles.row1} />
        <div className={styles.row2} />
        <div className={styles.pin} />
      </div>
    </div>
  );
}
