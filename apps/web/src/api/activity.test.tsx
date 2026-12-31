import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { expect, it, vi } from "vitest";
import { useActivity } from "./queries";

const list = vi.hoisted(() => vi.fn());
vi.mock("./index", () => ({ api: { activity: list } }));

it("fetches filtered activity one page at a time without duplicate rows when a new run arrives", async () => {
  const client = new QueryClient();
  const wrapper = ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  const rows = Array.from({ length: 102 }, (_, id) => ({ kind: "run", id: String(id), projectId: "P", fileId: "F" }));
  list.mockResolvedValueOnce(rows.slice(0, 101)).mockResolvedValueOnce(rows.slice(99));
  const { result } = renderHook(() => useActivity({ projectId: "P", kind: "run" }), { wrapper });
  await waitFor(() => expect(result.current.data).toHaveLength(100));
  expect(result.current.hasNextPage).toBe(true);
  expect(list).toHaveBeenCalledExactlyOnceWith({ projectId: "P", kind: "run", limit: 101, offset: 0 });
  await act(async () => { await result.current.fetchNextPage(); });
  await waitFor(() => expect(result.current.data).toEqual(rows));
  expect(list).toHaveBeenLastCalledWith({ projectId: "P", kind: "run", limit: 101, offset: 100 });
  expect(result.current.hasNextPage).toBe(false);
});
