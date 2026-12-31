import { type QueryClient, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { toast } from "@vangogh/ui";
import { api, type FontCatalog } from "../index";
import { queryClient } from "../client";
import { keys, errorMessage, reread } from "./cache";

/**
 * The fonts text can use. Re-read when the window regains focus (at most every 30 s): the server
 * answers from its cache unless fonts were installed or removed meanwhile (UF1.3).
 */
const fontQuery = { queryKey: keys.fonts, queryFn: () => api.listFonts(), staleTime: 30_000, gcTime: Infinity, retry: 1 };
export const useFonts = () => useQuery(fontQuery);

/** Thumbnails follow the editor's catalog without triggering another read. */
export const useFontRevision = () => useQuery({ ...fontQuery, enabled: false, select: (data) => data.revision }, queryClient).data;

/** The Google Fonts catalog (CAT.1; bundled with the server, so it loads offline too). */
export const useGoogleFonts = (enabled = true) => useQuery({ queryKey: keys.googleFonts, queryFn: () => api.googleFonts(), staleTime: Infinity, gcTime: Infinity, retry: 1, enabled });

/** A change can arrive before our own rescan, download or initial catalog read replies. */
export async function refreshFonts(qc: QueryClient, revision?: string): Promise<void> {
  if (qc.isMutating({ mutationKey: keys.fonts })) {
    await new Promise<void>((resolve) => {
      const off = qc.getMutationCache().subscribe(() => {
        if (qc.isMutating({ mutationKey: keys.fonts })) return;
        off();
        resolve();
      });
    });
  }
  if (revision) {
    const current = qc.getQueryCache().find<FontCatalog>({ queryKey: keys.fonts });
    if (current?.state.data?.revision === revision) return;
    if (current?.state.fetchStatus === "fetching") {
      const pending = await current.promise?.catch(() => undefined);
      if (pending?.revision === revision) return;
    }
  }
  // Also matches the nested Google catalog, which marks installed families.
  await reread(qc, { queryKey: keys.fonts });
}

function updateFonts(qc: QueryClient, { families, revision }: FontCatalog) {
  void qc.cancelQueries({ queryKey: keys.fonts, exact: true });
  const changed = qc.getQueryData<FontCatalog>(keys.fonts)?.revision !== revision;
  qc.setQueryData(keys.fonts, { families, revision });
  if (changed) void reread(qc, { queryKey: keys.googleFonts });
}

/** Download a Google family; the font list (and the catalog's `installed`) update with it. */
export function useInstallGoogleFont() {
  const qc = useQueryClient();
  return useMutation({
    mutationKey: keys.fonts,
    mutationFn: (family: string) => api.installGoogleFont(family),
    onSuccess: (data) => updateFonts(qc, data),
  });
}

/** Rescan the system's fonts now (Missing fonts ▸ Rescan fonts). */
export function useRescanFonts() {
  const qc = useQueryClient();
  return useMutation({ mutationKey: keys.fonts, mutationFn: () => api.rescanFonts(), onSuccess: (data) => updateFonts(qc, data) });
}

export const useProfile = () => useQuery({ queryKey: keys.profile, queryFn: () => api.getProfile(), staleTime: 60_000 });

export function useUpdateProfile() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (name: string) => api.updateProfile({ name }),
    onSuccess: (p) => {
      qc.setQueryData(keys.profile, p);
      toast({ tone: "success", title: "Name saved", description: `New comments are signed “${p.name}”.` });
    },
    onError: (err) => toast({ tone: "danger", title: "Couldn't save your name", description: errorMessage(err) }),
  });
}
