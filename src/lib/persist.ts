import { useEffect, useState } from "react";
import { currentMonth } from "./format";

/** useState that survives page switches and app restarts (localStorage). */
export function usePersisted<T>(key: string, init: T) {
  const state = useState<T>(() => {
    try {
      const s = localStorage.getItem(key);
      return s == null ? init : (JSON.parse(s) as T);
    } catch {
      return init;
    }
  });
  useEffect(() => {
    try { localStorage.setItem(key, JSON.stringify(state[0])); } catch { /* storage unavailable: keep in memory */ }
  }, [key, state[0]]);
  return state;
}

/** The reporting month shared by every page: pick it once, it stays until you pick another. */
export const useMonth = () => usePersisted("month", currentMonth());
