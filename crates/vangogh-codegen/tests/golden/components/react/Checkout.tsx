import { Button } from "./Button";
import styles from "./Checkout.module.css";

export default function Checkout() {
  return (
    <div className={styles.checkout}>
      <Button className={styles.button} label="Pay now" showIcon variant="primary" />
      <Button className={styles.button2} label="Cancel" variant="secondary" />
      <div className={styles.button3} data-component="Button">
        <p className={styles.label}>Button</p>
      </div>
    </div>
  );
}
