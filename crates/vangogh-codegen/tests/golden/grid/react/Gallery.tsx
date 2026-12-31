import styles from "./Gallery.module.css";

export default function Gallery() {
  return (
    <div className={styles.gallery}>
      <div className={styles.cell1} />
      <div className={styles.cell2} />
      <div className={styles.cell3} />
      <div className={styles.cell4} />
      <div className={styles.cell5} />
      <div className={styles.cell6} />
    </div>
  );
}
