import styles from "./Shapes.module.css";

export default function Shapes() {
  return (
    <div className={styles.shapes}>
      <svg className={styles.star} viewBox="0 0 48 48" preserveAspectRatio="none" aria-hidden="true">
        <path d="M24 0 L31.416 15.801 L48 18.334 L36 30.633 L38.833 48 L24 39.801 L9.167 48 L12 30.633 L0 18.334 L16.584 15.801 Z" fill="#F5A623" />
      </svg>
      <svg className={styles.triangle} viewBox="0 0 48 40" preserveAspectRatio="none" aria-hidden="true">
        <defs><radialGradient id="fill-1-3" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1" gradientTransform="matrix(24 0 0 20 24 20)"><stop offset="0" stopColor="#FFFFFF" /><stop offset="1" stopColor="#2D9D78" /></radialGradient></defs>
        <path d="M24 0 L48 40 L0 40 Z" fill="url(#fill-1-3)" stroke="#1E6B52" strokeWidth="2" strokeLinejoin="round" />
      </svg>
      <svg className={styles.divider} viewBox="0 -1 368 2" preserveAspectRatio="none" aria-hidden="true">
        <path d="M0 0 L368 0" fill="none" stroke="#C7C7CC" strokeWidth="1" strokeDasharray="4 2" />
      </svg>
      <svg className={styles.icon} viewBox="0 0 32 20" preserveAspectRatio="none" aria-hidden="true">
        <path d="M0 0 L26.233 0 C32.791 0 34.977 10 26.233 20 L0 20 Z M6.558 6 L13.116 6 L13.116 12 L6.558 12 Z" fill="#7B61FF" fillRule="evenodd" />
      </svg>
      <div className={styles.rotated} />
      <div className={styles.flipped} />
      <div className={styles.glow} />
      <div className={styles.glass} />
      <svg className={styles.union} viewBox="0 0 70 50" preserveAspectRatio="none" aria-hidden="true">
        <path d="M0 0 L50 0 L50 50 L0 50 Z M50 10 C61.046 10 70 18.954 70 30 C70 41.046 61.046 50 50 50 C38.954 50 30 41.046 30 30 C30 18.954 38.954 10 50 10 Z" fill="#2D9D78" />
      </svg>
      <svg className={styles.ring} viewBox="0 0 50 50" preserveAspectRatio="none" aria-hidden="true">
        <path d="M25 0 C38.807 0 50 11.193 50 25 C50 38.807 38.807 50 25 50 C11.193 50 0 38.807 0 25 C0 11.193 11.193 0 25 0 Z M25 15 C30.523 15 35 19.477 35 25 C35 30.523 30.523 35 25 35 C19.477 35 15 30.523 15 25 C15 19.477 19.477 15 25 15 Z" fill="#1473E6" fillRule="evenodd" />
      </svg>
      <img className={styles.photo} src={new URL("./assets/abababababababababababababababababababababababababababababababab", import.meta.url).href} alt="Team photo" />
      <div className={styles.dots}>
        <div className={styles.dot1} />
        <div className={styles.dot2} />
      </div>
    </div>
  );
}
