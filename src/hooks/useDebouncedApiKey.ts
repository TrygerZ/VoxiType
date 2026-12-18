import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { debounce } from "../lib/debounce";
import { formatTauriError } from "../lib/tauri";
import { toast } from "../components/ui/Toast";

// Debounce window before the API key is encrypted + written to SQLite, so the
// crypto write and "saved" toast don't fire on every keystroke.
const API_KEY_DEBOUNCE_MS = 600;

export interface DebouncedApiKey {
  localKey: string;
  onKeyChange: (value: string) => void;
}

async function persistApiKey(
  update: (key: string, value: unknown) => Promise<void>,
  settingKey: string,
  value: string,
  savedLabel: string,
) {
  try {
    await update(settingKey, value);
    if (value.trim()) toast(savedLabel);
  } catch (e: unknown) {
    toast(formatTauriError(e), "error");
  }
}

// Holds an encrypted provider API key in local state for responsive typing
// while debouncing the persist. Resyncs when storeValue or settingKey changes.
export function useDebouncedApiKey(
  storeValue: string,
  update: (key: string, value: unknown) => Promise<void>,
  savedLabel: string,
  settingKey = "groq_api_key",
): DebouncedApiKey {
  const [localKey, setLocalKey] = useState(storeValue);
  const savedLabelRef = useRef(savedLabel);
  savedLabelRef.current = savedLabel;
  const lastPersistedRef = useRef<string | null>(null);
  const prevSettingKeyRef = useRef(settingKey);

  useEffect(() => {
    if (prevSettingKeyRef.current !== settingKey) {
      prevSettingKeyRef.current = settingKey;
      lastPersistedRef.current = null;
      setLocalKey(storeValue);
      return;
    }
    if (storeValue === lastPersistedRef.current) {
      return;
    }
    setLocalKey(storeValue);
  }, [settingKey, storeValue]);

  const persist = useCallback(
    (value: string) => {
      lastPersistedRef.current = value;
      void persistApiKey(update, settingKey, value, savedLabelRef.current);
    },
    [update, settingKey],
  );

  const debouncedPersist = useMemo(
    () => debounce(persist, API_KEY_DEBOUNCE_MS),
    [persist],
  );

  useEffect(() => {
    return () => {
      // Flush, not cancel: a key typed within the debounce window must persist
      // on unmount or provider switch instead of being silently dropped.
      debouncedPersist.flush();
    };
  }, [debouncedPersist]);

  const onKeyChange = (value: string) => {
    setLocalKey(value);
    debouncedPersist(value);
  };

  return { localKey, onKeyChange };
}
