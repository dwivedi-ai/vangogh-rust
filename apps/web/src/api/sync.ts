import type { Pick } from "@vangogh/engine";

export function sendDecisionBeacon(fileId: string, sid: number, runId: string, kind: "accept" | "reject", only?: Pick[]) {
  if (typeof navigator === "undefined" || typeof navigator.sendBeacon !== "function") return false;
  const body = new Blob([JSON.stringify({ runId, kind, only })], { type: "application/json" });
  return navigator.sendBeacon(`/api/files/${encodeURIComponent(fileId)}/sessions/${sid}/decision`, body);
}
