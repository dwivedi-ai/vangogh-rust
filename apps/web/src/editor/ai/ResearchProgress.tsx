import type { StepSummary } from "@vangogh/engine";

/** Only an explicit question marker associates an operation with a
 * question. Unmarked native activity remains in the run transcript. */
export function ResearchProgress({ active, questions, steps }: {
  active: boolean; questions: string[]; steps: readonly StepSummary[];
}) {
  const rows = questions.map(() => ({ status: active ? "Waiting" : "No recorded activity", sources: new Set<string>() }));
  let row: typeof rows[number] | undefined;
  for (const { tool, ok, summary, native } of steps) {
    if (tool === "begin_question") {
      row = ok && /^R[1-8]$/.test(summary) ? rows[Number(summary.slice(1)) - 1] : undefined;
      if (row) row.status = active ? "Checking" : "Started";
    } else if (row && ok && tool === "save_note") {
      row.status = "Note saved";
      row = undefined;
    } else if (row && ok && (tool === "fetch_page" || native?.effect === "web")) {
      row.status = summary;
      row.sources.add(summary);
    }
  }
  return <ol className="rs-plan__questions">
    {questions.map((question, i) => {
      const current = rows[i]!;
      return <li className="rs-plan__meta" key={i}>
        R{i + 1} · {question} · {current.status}
        {[...current.sources].map((source) => source !== current.status && <div key={source}>{source}</div>)}
      </li>;
    })}
  </ol>;
}
