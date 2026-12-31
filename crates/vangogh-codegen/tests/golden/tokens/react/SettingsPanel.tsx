import { Switch } from "@/components/Switch";
import styles from "./SettingsPanel.module.css";

export default function SettingsPanel() {
  return (
    <div className={styles.settingsPanel}>
      <p className={styles.notifications}>Notifications</p>
      <button className={styles.save} type="button" aria-label="Save settings" />
      <Switch className={styles.toggle} checked label="Email alerts" size="md" />
    </div>
  );
}
