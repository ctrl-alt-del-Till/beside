import { useLayoutEffect, useState, type RefObject } from "react";
import { t } from "../i18n";

/** Lower case, without accents, umlauts as "ae" etc. and without hyphens (so "bit-perfekt" = "bitperfekt"). */
export function fold(text: string): string {
  return text
    .toLowerCase()
    .replace(/ä/g, "ae")
    .replace(/ö/g, "oe")
    .replace(/ü/g, "ue")
    .replace(/ß/g, "ss")
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .replace(/[-_]/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

/** The query plus the words its synonyms stand for (e.g. "bit perfect" also finds "exklusiv"). */
export function searchTerms(query: string, synonyms: Record<string, string[]>): string[] {
  const q = fold(query);
  if (!q) return [];
  const terms = new Set([q]);
  for (const [key, words] of Object.entries(synonyms)) {
    const k = fold(key);
    // "bit perf" while typing also counts; a key inside a longer query too.
    if (k.startsWith(q) || q.includes(k)) for (const w of words) terms.add(fold(w));
  }
  return [...terms];
}

const matchesAny = (el: Element, terms: string[]) => {
  const text = fold(el.textContent ?? "");
  return terms.some((term) => text.includes(term));
};

/**
 * Filters the settings dialog in place: sections without a hit are hidden, and inside a section
 * whose heading does not match, rows (`.setting-row`) without a hit are hidden too. Other content
 * of a matching section (hints, buttons) stays, so nothing is shown out of context. Returns the
 * number of visible sections (null without a query).
 */
export function useSettingsFilter(grid: RefObject<HTMLElement | null>, query: string): number | null {
  const [visible, setVisible] = useState<number | null>(null);
  useLayoutEffect(() => {
    const root = grid.current;
    if (!root) return;
    const terms = searchTerms(query, t.settings.searchSynonyms);
    const apply = () => {
      let count = 0;
      for (const section of root.querySelectorAll<HTMLElement>(":scope > .settings-section")) {
        const rows = [...section.querySelectorAll<HTMLElement>(":scope > .setting-row, :scope > * > .setting-row")];
        if (!terms.length) {
          section.hidden = false;
          rows.forEach((r) => (r.hidden = false));
          continue;
        }
        const heading = section.querySelector("h3");
        const headingHit = !!heading && matchesAny(heading, terms);
        const rowHits = rows.map((r) => matchesAny(r, terms));
        const hit = headingHit || matchesAny(section, terms);
        section.hidden = !hit;
        const filterRows = hit && !headingHit && rowHits.some(Boolean);
        rows.forEach((r, i) => (r.hidden = filterRows && !rowHits[i]));
        if (hit) count++;
      }
      setVisible(terms.length ? count : null);
    };
    apply();
    if (!terms.length) return;
    // Parts of the dialog load later (devices, accounts): filter them as they appear.
    const observer = new MutationObserver(apply);
    observer.observe(root, { childList: true, subtree: true, characterData: true });
    return () => observer.disconnect();
  }, [grid, query]);
  return visible;
}
