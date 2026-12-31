import styles from "./EdgeCases.module.css";

export default function EdgeCases() {
  return (
    <div className={styles.edgeCases}>
      <p className={styles.quotesDoubleSingle} aria-label={"A \"quoted\" label & more"}>{"Quotes \"double\" & 'single'"}</p>
      <p className={styles.scriptAlertXScriptStyle}>{"<script>alert('x')</script> & </style>"}</p>
      <p className={styles.emojiUnicode}>Emoji 🚀✨ — ünïcödé ✓</p>
      <p className={styles.lineOneLineTwoIndented}>{"Line one\nLine two\n  indented"}</p>
      <p className={styles.backslashDollarXBracesEnd}>{"Backslash \\ $dollar ${x} {braces} */ -- end"}</p>
    </div>
  );
}
