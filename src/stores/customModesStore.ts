import { create } from "zustand";

import {
  createCustomMode,
  deleteCustomMode,
  formatTauriError,
  getCustomModes,
  updateCustomMode,
} from "../lib/tauri";
import type { CustomMode, CustomModeInput } from "../types/app";
import { useSettingsStore } from "./settingsStore";

interface CustomModesStore {
  modes: CustomMode[];
  loading: boolean;
  loaded: boolean;
  error: string | null;
  load: () => Promise<void>;
  create: (input: CustomModeInput) => Promise<CustomMode>;
  update: (id: string, input: CustomModeInput) => Promise<CustomMode>;
  remove: (id: string) => Promise<void>;
  reset: () => void;
}

const INITIAL_STATE = {
  modes: [] as CustomMode[],
  loading: false,
  loaded: false,
  error: null as string | null,
};

export const useCustomModesStore = create<CustomModesStore>((set) => ({
  ...INITIAL_STATE,

  load: async () => {
    set({ loading: true, error: null });
    try {
      const modes = await getCustomModes();
      set({ modes, loading: false, loaded: true, error: null });
    } catch (err: unknown) {
      set({ loading: false, loaded: true, error: formatTauriError(err) });
    }
  },

  create: async (input) => {
    try {
      const created = await createCustomMode(input);
      set((state) => ({ modes: [...state.modes, created], error: null }));
      return created;
    } catch (err: unknown) {
      set({ error: formatTauriError(err) });
      throw err;
    }
  },

  update: async (id, input) => {
    try {
      const updated = await updateCustomMode(id, input);
      set((state) => ({
        modes: state.modes.map((mode) => (mode.id === id ? updated : mode)),
        error: null,
      }));
      return updated;
    } catch (err: unknown) {
      set({ error: formatTauriError(err) });
      throw err;
    }
  },

  remove: async (id) => {
    try {
      await deleteCustomMode(id);
      set((state) => ({
        modes: state.modes.filter((mode) => mode.id !== id),
        error: null,
      }));
      // Refresh settings so an active_mode reset to "dictation" shows immediately.
      await useSettingsStore.getState().load();
    } catch (err: unknown) {
      set({ error: formatTauriError(err) });
      throw err;
    }
  },

  reset: () => {
    set({ ...INITIAL_STATE, modes: [] });
  },
}));
