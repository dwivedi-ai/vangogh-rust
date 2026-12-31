import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { PropsWithChildren } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { api, type FileMeta } from "./index";
import { keys, useAllFiles, useRecentFiles, useUpdateFile } from "./queries";

afterEach(() => vi.restoreAllMocks());

const files = Array.from({ length: 51 }, (_, index): FileMeta => ({
  id: String(index), projectId: "p", projectName: "Shop", name: "Checkout " + index,
  createdAt: "2026-01-01", updatedAt: "2026-02-01", lastOpenedAt: null, starred: false,
  pageCount: 1, screenCount: 0, thumbnailUrl: null,
}));

function provider(client: QueryClient) {
  return function Provider({ children }: PropsWithChildren) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  };
}

it("keeps files beyond the Recent limit when both views share a query client", async () => {
  const client = new QueryClient();
  const all = vi.spyOn(api, "listFiles").mockResolvedValue(files);
  vi.spyOn(api, "recentFiles").mockResolvedValue(files.slice(0, 50));
  const { result } = renderHook(() => ({ recent: useRecentFiles(), all: useAllFiles() }), { wrapper: provider(client) });
  await waitFor(() => expect(result.current.all.data).toHaveLength(51));
  expect(all).toHaveBeenCalledWith();
  expect(result.current.recent.data).toHaveLength(50);
  expect(result.current.all.data?.at(-1)?.id).toBe("50");
});

it("renames optimistically in All files and restores the row if save fails", async () => {
  const client = new QueryClient();
  client.setQueryData(keys.allFiles, files);
  let refuse!: (error: Error) => void;
  const update = new Promise<FileMeta>((_, reject) => { refuse = reject; });
  vi.spyOn(api, "updateFile").mockReturnValue(update);
  const { result } = renderHook(useUpdateFile, { wrapper: provider(client) });
  const last = () => client.getQueryData<FileMeta[]>(keys.allFiles)?.at(-1)?.name;
  act(() => result.current.mutate({ id: "50", patch: { name: "Payment" } }));
  await waitFor(() => expect(last()).toBe("Payment"));
  refuse(new Error("Read-only folder"));
  await waitFor(() => expect(result.current.isError).toBe(true));
  expect(last()).toBe("Checkout 50");
  expect(client.getQueryState(keys.allFiles)?.isInvalidated).toBe(true);
});
