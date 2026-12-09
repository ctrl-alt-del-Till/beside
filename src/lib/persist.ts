import { useState } from "react";

/** String state remembered in localStorage (small UI preferences). */
export function usePersistentState<T extends string>(key: string, initial: T, allowed: readonly T[]): [T, (v: T) => void] {
  const [value, setValue] = useState<T>(() => {
    const saved = localStorage.getItem(key);
    return allowed.includes(saved as T) ? (saved as T) : initial;
  });
  const set = (v: T) => {
    localStorage.setItem(key, v);
    setValue(v);
  };
  return [value, set];
}
