import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { modalRoot } from "../lib/modal";

interface Props {
  /** Click position. The menu opens to the right and below, or flips left/up if it would leave the window. */
  x: number;
  y: number;
  onClose: () => void;
  children: ReactNode;
}

const MARGIN = 8;

export function Menu({ x, y, onClose, children }: Props) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const { width, height } = el.getBoundingClientRect();
    let left = x + width + MARGIN > window.innerWidth ? x - width : x;
    let top = y + height + MARGIN > window.innerHeight ? y - height : y;
    left = Math.max(MARGIN, Math.min(left, window.innerWidth - width - MARGIN));
    top = Math.max(MARGIN, Math.min(top, window.innerHeight - height - MARGIN));
    setPos({ left, top });
  }, [x, y]);

  return createPortal(
    <div
      className="menu-backdrop"
      // Portals pass events up the React tree; keep clicks from reaching e.g. an album card.
      onClick={(e) => {
        e.stopPropagation();
        onClose();
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }}
      onKeyDown={(e) => e.key === "Escape" && onClose()}
    >
      <div
        ref={ref}
        className="menu"
        role="menu"
        // Invisible until measured, so it never flashes at the wrong spot.
        style={pos ? pos : { left: x, top: y, visibility: "hidden" }}
        onClick={(e) => e.stopPropagation()}
        onContextMenu={(e) => {
          e.preventDefault();
          e.stopPropagation();
        }}
      >
        {children}
      </div>
    </div>,
    modalRoot(),
  );
}
