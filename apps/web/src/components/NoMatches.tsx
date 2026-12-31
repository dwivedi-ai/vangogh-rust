import { Button } from "@vangogh/ui";

/**
 * A filtered collection with nothing left (S-02b § 6): say what was searched and offer to clear
 * it. The search field stays above, so this never reads as an empty workspace.
 */
export function NoMatches({ query, clear }: { query: string; clear: () => void }) {
  const q = query.trim();
  return (
    <div className="no-matches" role="status">
      <p>{q ? `No files match “${q}”.` : "No files match these filters."}</p>
      <Button variant="secondary" onClick={clear}>{q ? "Clear search" : "Clear filters"}</Button>
    </div>
  );
}
