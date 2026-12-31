import styles from "./Login.module.css";

export default function Login() {
  return (
    <div className={styles.login}>
      <p className={styles.welcomeBack}>Welcome back</p>
      <p className={styles.signInToContinueToVanGogh}>Sign in to continue to vanGogh</p>
      <div className={styles.emailField}>
        <p className={styles.youExampleCom}>you@example.com</p>
      </div>
      <div className={styles.passwordField}>
        <p className={styles.password}>Password</p>
      </div>
      <div className={styles.signInButton}>
        <p className={styles.signIn}>Sign in</p>
      </div>
    </div>
  );
}
