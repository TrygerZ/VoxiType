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
    const created = await createCustomMode(input);
    set((state) => ({ modes: [...state.modes, created] }));
    return created;
  },

  update: async (id, input) => {
    const updated = await updateCustomMode(id, input);
    set((state) => ({
      modes: state.modes.map((mode) => (mode.id === id ? updated : mode)),
    }));
    return updated;
  },

  remove: async (id) => {
    await deleteCustomMode(id);
    set((state) => ({
      modes: state.modes.filter((mode) => mode.id !== id),
    }));
    // Refresh settings so an active_mode reset to "dictation" shows immediately.
    await useSettingsStore.getState().load();
  },

  reset: () => {
    set({ ...INITIAL_STATE, modes: [] });
  },
}));
