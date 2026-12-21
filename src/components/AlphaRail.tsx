import { useLayoutEffect, useMemo, useState } from "react";
import { t } from "../i18n";
import { fold } from "../lib/settingsSearch";
import { useScrollElement } from "../lib/scroll";

export const RAIL_LETTERS = ["#", ..."ABCDEFGHIJKLMNOPQRSTUVWXYZ"];
/** Shorter lists scroll fast enough without a rail. */
export const RAIL_MIN_ITEMS = 40;

/** Rail letter of a name: first letter without accents ("Ärzte" → "A"), "#" for digits and signs. */
export function railLetter(name: string): string {
  const c = fold(name).charAt(0).toUpperCase();
  return c >= "A" && c <= "Z" ? c : "#";
}

/** Index of the first item for each letter. */
export function firstIndexByLetter<T>(items: T[], name: (item: T) => string): Map<string, number> {
  const first = new Map<string, number>();
  items.forEach((item, i) => {
    const l = railLetter(name(item));
    if (!first.has(l)) first.set(l, i);
  });
  return first;
}

/**
 * A–Z rail on the right edge of a long list: a click (or dragging along it) jumps to the first
 * item of a letter. Letters without items are dimmed and lead to the next letter that has some.
 * Stays in view while the page scrolls.
 */
export function AlphaRail({ first, onJump }: { first: Map<string, number>; onJump: (index: number) => void }) {
  const scrollEl = useScrollElement();
  const [height, setHeight] = useState(0);
  useLayoutEffect(() => {
    if (!scrollEl) return;
    const measure = () => setHeight(scrollEl.clientHeight);
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(scrollEl);
    return () => ro.disconnect();
  }, [scrollEl]);

  /** For every letter the item to jump to: its own first item or the next letter's. */
  const targets = useMemo(() => {
    const out: (number | null)[] = [];
    let next: number | null = null;
    for (let i = RAIL_LETTERS.length - 1; i >= 0; i--) {
      next = first.get(RAIL_LETTERS[i]) ?? next;
      out[i] = next;
    }
    return out;
  }, [first]);

  const [active, setActive] = useState<string | null>(null);
  const jumpAt = (x: number, y: number) => {
    const el = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-letter]");
    const letter = el?.dataset.letter;
    if (!letter || letter === active) return;
    setActive(letter);
    const target = targets[RAIL_LETTERS.indexOf(letter)];
    if (target !== null) onJump(target);
  };

  // Too little room for readable letters: no rail.
  if (height < 260) return null;
  return (
    <div className="alpha-anchor">
      <nav
        className="alpha-rail"
        aria-label={t.libviews.alphaRail}
        style={{ height: Math.min(RAIL_LETTERS.length * 26, height - 40) }}
        onPointerDown={(e) => {
          e.currentTarget.setPointerCapture(e.pointerId);
          jumpAt(e.clientX, e.clientY);
        }}
        onPointerMove={(e) => e.buttons === 1 && jumpAt(e.clientX, e.clientY)}
        onPointerUp={() => setActive(null)}
        onPointerCancel={() => setActive(null)}
      >
        {RAIL_LETTERS.map((l, i) => (
          <button
            key={l}
            type="button"
            data-letter={l}
            className={`${first.has(l) ? "" : "empty"}${active === l ? " active" : ""}`}
            tabIndex={first.has(l) ? 0 : -1}
            aria-label={t.libviews.jumpTo(l)}
            // Keyboard: Enter/Space; the pointer already jumped on pointerdown.
            onClick={(e) => e.detail === 0 && targets[i] !== null && onJump(targets[i]!)}
          >
            {l}
          </button>
        ))}
      </nav>
    </div>
  );
}
