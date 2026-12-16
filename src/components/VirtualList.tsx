import { useVirtualizer } from "@tanstack/react-virtual";
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useScrollElement } from "../lib/scroll";
import { useAppearance } from "../lib/theme";

interface Props<T> {
  items: T[];
  rowHeight: number;
  getKey: (item: T) => string | number;
  renderRow: (item: T) => ReactNode;
}

/** Fixed-height rows, virtualized against the scrolling content area. */
export function VirtualList<T>({ items, rowHeight: comfortable, getKey, renderRow }: Props<T>) {
  const rowHeight = useAppearance().density === "compact" ? Math.round(comfortable * 0.8) : comfortable;
  const scrollEl = useScrollElement();
  const ref = useRef<HTMLDivElement>(null);
  const [scrollMargin, setScrollMargin] = useState(0);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !scrollEl) return;
    const measure = () =>
      setScrollMargin(el.getBoundingClientRect().top - scrollEl.getBoundingClientRect().top + scrollEl.scrollTop);
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(scrollEl);
    return () => ro.disconnect();
  }, [scrollEl]);

  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => scrollEl,
    estimateSize: () => rowHeight,
    overscan: 8,
    scrollMargin,
    getItemKey: (i) => getKey(items[i]),
  });

  return (
    <div ref={ref} className="virtual-list" style={{ height: virtualizer.getTotalSize() }}>
      {virtualizer.getVirtualItems().map((v) => (
        <div
          key={v.key}
          className="virtual-row"
          style={{ height: rowHeight, transform: `translateY(${v.start - scrollMargin}px)` }}
        >
          {renderRow(items[v.index])}
        </div>
      ))}
    </div>
  );
}
