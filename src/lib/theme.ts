/** Color schemes: only the accent color changes. The CSS lives in styles.css (:root[data-theme]). */
export type Theme = "amber" | "pink" | "turquoise";

export const THEMES: { id: Theme; label: string; color: string }[] = [
  { id: "amber", label: "Bernstein", color: "#f5a524" },
  { id: "pink", label: "Pink", color: "#ff2e88" },
  { id: "turquoise", label: "Türkis", color: "#3bd6c6" },
];

const KEY = "ui.theme";

export function loadTheme(): Theme {
  const saved = localStorage.getItem(KEY);
  return THEMES.some((t) => t.id === saved) ? (saved as Theme) : "amber";
}

export function applyTheme(theme: Theme) {
  if (theme === "amber") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
  localStorage.setItem(KEY, theme);
}
