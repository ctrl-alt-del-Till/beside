import { ChevronLeft, ChevronRight } from "lucide-react";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { t } from "../i18n";

/**
 * Horizontal row without a scrollbar: soft fades at the edges and round arrow buttons that
 * appear on hover (or keyboard focus) and page by the visible width. Trackpads and Shift+wheel
 * scroll as usual; items snap into place.
 */
export function Carousel({ className = "", children }: { className?: string; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const [edges, setEdges] = useState({ start: true, end: true });

  const update = useCallback(() => {
    const el = ref.current;
    if (!el) return;
    const max = el.scrollWidth - el.clientWidth;
    setEdges({ start: el.scrollLeft <= 2, end: el.scrollLeft >= max - 2 });
  }, []);

  // Set up once: size changes of the row and its items, and items coming or going, update the edges.
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(update);
    const observeAll = () => {
      ro.disconnect();
      ro.observe(el);
      for (const child of el.children) ro.observe(child);
      update();
    };
    observeAll();
    const mo = new MutationObserver(observeAll);
    mo.observe(el, { childList: true });
    return () => {
      mo.disconnect();
      ro.disconnect();
    };
  }, [update]);

  const page = (dir: 1 | -1) => {
    const el = ref.current;
    if (el) el.scrollBy({ left: dir * el.clientWidth * 0.85, behavior: "smooth" });
  };

  return (
    <div className={`carousel${edges.start ? "" : " can-back"}${edges.end ? "" : " can-forward"}`}>
      <div ref={ref} className={`carousel-track ${className}`} onScroll={update}>
        {children}
      </div>
      {!edges.start && (
        <button className="carousel-btn back" onClick={() => page(-1)} aria-label={t.common.scrollBack} title={t.common.scrollBack}>
          <ChevronLeft size={20} />
        </button>
      )}
      {!edges.end && (
        <button className="carousel-btn forward" onClick={() => page(1)} aria-label={t.common.scrollForward} title={t.common.scrollForward}>
          <ChevronRight size={20} />
        </button>
      )}
    </div>
  );
}
