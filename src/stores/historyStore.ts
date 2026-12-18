import { create } from "zustand";
import { debounce } from "../lib/debounce";
import type { HistoryFilter, TranscriptionEntry } from "../types/app";
import {
  clearHistory,
  deleteHistory,
  formatTauriError,
  getHistory,
  pinHistory,
  searchHistory,
} from "../lib/tauri";

/** Page size for history queries and search pagination; also the load-more step. */
const HISTORY_PAGE_SIZE = 100;

function buildHistoryFilter(
  modeFilter: string,
  pinnedOnly: boolean,
  offset: number,
): HistoryFilter {
  const filter: HistoryFilter = {
    limit: HISTORY_PAGE_SIZE,
    offset,
  };
  if (modeFilter) filter.mode = modeFilter;
  if (pinnedOnly) filter.pinned_only = true;
  return filter;
}

interface HistoryStore {
  items: TranscriptionEntry[];
  loading: boolean;
  error: string | null;
  query: string;
  modeFilter: string;
  pinnedOnly: boolean;
  hasMore: boolean;
  load: () => Promise<void>;
  loadMore: () => Promise<void>;
  search: (query: string) => Promise<void>;
  setModeFilter: (mode: string) => Promise<void>;
  setPinnedOnly: (pinned: boolean) => Promise<void>;
  resetFilters: () => Promise<void>;
  remove: (id: string) => Promise<void>;
  clear: (keepPinned?: boolean) => Promise<void>;
  togglePin: (id: string, pinned: boolean) => Promise<void>;
}

export const useHistoryStore = create<HistoryStore>((set, get) => {
  // Monotonic token: every fetch captures the current value and only commits
  // its result if it is still the latest. Prevents a slow in-flight request
  // (e.g. an earlier search) from overwriting fresher results out of order.
  let requestSeq = 0;

  const fetchItems = async (q: string, seq: number) => {
    const trimmed = q.trim();
    const { modeFilter, pinnedOnly } = get();
    const filter = buildHistoryFilter(modeFilter, pinnedOnly, 0);
    set({ loading: true, error: null });
    try {
      const items = trimmed
        ? await searchHistory(trimmed, filter)
        : await getHistory(filter);
      if (seq === requestSeq) {
        set({
          items,
          loading: false,
          error: null,
          hasMore: items.length === HISTORY_PAGE_SIZE,
        });
      }
    } catch (err: unknown) {
      if (seq === requestSeq) {
        set({ loading: false, error: formatTauriError(err) });
      }
    }
  };

  const doSearch = debounce(async (q: string) => {
    await fetchItems(q, ++requestSeq);
  }, 300);

  return {
    items: [],
    loading: false,
    error: null,
    query: "",
    modeFilter: "",
    pinnedOnly: false,
    hasMore: false,

    load: async () => {
      doSearch.cancel();
      await fetchItems(get().query, ++requestSeq);
    },

    loadMore: async () => {
      if (get().loading || !get().hasMore) return;
      const seq = ++requestSeq;
      const { query, modeFilter, pinnedOnly, items } = get();
      const trimmed = query.trim();
      const filter = buildHistoryFilter(modeFilter, pinnedOnly, items.length);
      set({ loading: true, error: null });
      try {
        const page = trimmed
          ? await searchHistory(trimmed, filter)
          : await getHistory(filter);
        if (seq === requestSeq) {
          set((s) => ({
            items: [...s.items, ...page],
            loading: false,
            error: null,
            hasMore: page.length === HISTORY_PAGE_SIZE,
          }));
        }
      } catch (err: unknown) {
        if (seq === requestSeq) {
          set({ loading: false, error: formatTauriError(err) });
        }
      }
    },

    search: async (query) => {
      set({ query, error: null });
      if (!query.trim()) {
        doSearch.cancel();
        await fetchItems("", ++requestSeq);
        return;
      }
      doSearch(query);
    },

    setModeFilter: async (modeFilter) => {
      doSearch.cancel();
      set({ modeFilter, error: null });
      await fetchItems(get().query, ++requestSeq);
    },

    setPinnedOnly: async (pinnedOnly) => {
      doSearch.cancel();
      set({ pinnedOnly, error: null });
      await fetchItems(get().query, ++requestSeq);
    },

    resetFilters: async () => {
      doSearch.cancel();
      set({ query: "", modeFilter: "", pinnedOnly: false, error: null });
      await fetchItems("", ++requestSeq);
    },

    // Each mutation bumps the token so an in-flight fetch cannot commit stale
    // items afterwards and resurrect the row just deleted. Clearing `loading`
    // here releases the flag the discarded fetch would otherwise leave set. On
    // failure the discarded fetch's clear is skipped, so the catch clears it too
    // before rethrowing; otherwise `loading` would stay stuck true.
    remove: async (id) => {
      ++requestSeq;
      try {
        await deleteHistory(id);
        set((s) => ({
          items: s.items.filter((i) => i.id !== id),
          loading: false,
        }));
      } catch (err) {
        set({ loading: false });
        throw err;
      }
    },

    clear: async (keepPinned = true) => {
      ++requestSeq;
      try {
        await clearHistory(keepPinned);
        set((s) => ({
          items: keepPinned ? s.items.filter((i) => i.is_pinned) : [],
          loading: false,
        }));
      } catch (err) {
        set({ loading: false });
        throw err;
      }
    },

    togglePin: async (id, pinned) => {
      ++requestSeq;
      try {
        await pinHistory(id, pinned);
        set((s) => ({
          items:
            !pinned && s.pinnedOnly
              ? s.items.filter((i) => i.id !== id)
              : s.items.map((i) =>
                  i.id === id ? { ...i, is_pinned: pinned } : i,
                ),
          loading: false,
        }));
      } catch (err) {
        set({ loading: false });
        throw err;
      }
    },
  };
});
