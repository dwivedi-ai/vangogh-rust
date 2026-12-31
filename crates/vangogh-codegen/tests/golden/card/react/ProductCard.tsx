import styles from "./ProductCard.module.css";

export default function ProductCard() {
  return (
    <div className={styles.productCard}>
      <div className={styles.hero} />
      <h2 className={styles.vanGoghPro}>vanGogh Pro</h2>
      <p className={styles.designWithAnAiThatEditsThroughTheSameCommandsYouDo}>Design with an AI that edits through the same commands you do.</p>
      <div className={styles.actions}>
        <p className={styles.text12Mo}>$12/mo</p>
        <button className={styles.getStarted} type="button">
          <span className={styles.getStarted2}>Get started</span>
        </button>
      </div>
    </div>
  );
}
