import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { expect, it, vi } from "vitest";
import { useSession } from "./queries";
import { useSessionList } from "../components/useSessionList";

const { getSession, listSessions } = vi.hoisted(() => ({ getSession: vi.fn(), listSessions: vi.fn() }));
vi.mock("./index", () => ({ api: { getSession, listSessions } }));

function provider() {
  const client = new QueryClient();
  return ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>;
}

it("reads earlier messages by exclusive run ID and keeps the latest metadata", async () => {
  const runs = Array.from({ length: 50 }, (_, i) => ({ runId: String(i) }));
  getSession.mockResolvedValueOnce({ id: "S", name: "Latest", older: "18", runs: runs.slice(18) })
    .mockResolvedValueOnce({ id: "S", name: "Earlier", runs: runs.slice(0, 18) });
  const { result } = renderHook(() => useSession("P", "S"), { wrapper: provider() });
  await waitFor(() => expect(result.current.data?.runs).toHaveLength(32));
  expect(getSession).toHaveBeenCalledExactlyOnceWith("P", "S", null);
  await act(async () => { await result.current.fetchNextPage(); });
  await waitFor(() => expect(result.current.data?.runs).toEqual(runs));
  expect(getSession).toHaveBeenLastCalledWith("P", "S", "18");
  expect(result.current.data?.name).toBe("Latest");
  expect(result.current.hasNextPage).toBe(false);
});

it("searches every summary and reveals more rows without reading transcripts", async () => {
  const sessions = Array.from({ length: 75 }, (_, i) => ({ id: String(i), name: `Idea ${i}`, archived: i > 70 }));
  listSessions.mockResolvedValueOnce(sessions);
  const { result } = renderHook(() => useSessionList("P"), { wrapper: provider() });
  await waitFor(() => expect(result.current.list).toHaveLength(50));
  act(() => result.current.more!());
  expect(result.current.list).toHaveLength(71);
  act(() => result.current.search("idea 7"));
  expect(result.current.list.map((s) => s.id)).toEqual(["7", "70"]);
  act(() => result.current.toggle());
  expect(result.current.list).toEqual(sessions.slice(71));
  expect(listSessions).toHaveBeenCalledTimes(1);
});
