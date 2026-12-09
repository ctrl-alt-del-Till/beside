/**
 * UI language. Texts live in typed dictionaries (de.ts is the reference, en.ts must match it),
 * so a missing translation is a type error. Switching the language reloads the UI once;
 * playback runs in Rust and keeps going.
 */
import { de, type Messages } from "./de";
import { en } from "./en";

export type Lang = "de" | "en";

export const LANGS: { id: Lang; label: string }[] = [
  { id: "de", label: "Deutsch" },
  { id: "en", label: "English" },
];

const KEY = "ui.lang";

function detect(): Lang {
  const saved = localStorage.getItem(KEY);
  if (saved === "de" || saved === "en") return saved;
  return navigator.language.toLowerCase().startsWith("de") ? "de" : "en";
}

export const lang: Lang = detect();
/** Locale for numbers and dates. */
export const locale = lang === "de" ? "de-DE" : "en-US";
export const t: Messages = lang === "en" ? en : de;

document.documentElement.lang = lang;

export function setLang(next: Lang) {
  if (next === lang) return;
  localStorage.setItem(KEY, next);
  location.reload();
}
