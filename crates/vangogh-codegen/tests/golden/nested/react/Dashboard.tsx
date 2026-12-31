import styles from "./Dashboard.module.css";

export default function Dashboard() {
  return (
    <div className={styles.dashboard}>
      <div className={styles.header}>
        <div className={styles.logo} />
        <p className={styles.overview}>Overview</p>
        <div className={styles.avatar} />
      </div>
      <div className={styles.stats}>
        <div className={styles.revenue} />
        <div className={styles.users} />
        <div className={styles.more} />
        <div className={styles.badge} />
      </div>
      <div className={styles.tags}>
        <div className={styles.tag1} />
        <div className={styles.tag2} />
        <div className={styles.tag3} />
        <div className={styles.tag4} />
        <div className={styles.tag5} />
      </div>
      <div className={styles.footer}>
        <p className={styles.lastSync}>Last sync</p>
        <p className={styles.text2MinutesAgo}>2 minutes ago</p>
      </div>
    </div>
  );
}
