import { t } from "../i18n";
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { createPortal } from "react-dom";
import { modalRoot } from "../lib/modal";

const HOVER_DELAY = 400;
const HIDE_DELAY = 150;

interface Props {
  comment: string | null;
  trackTitle: string;
  onSave: (text: string) => Promise<void>;
}

/**
 * One line, cut off with "…" by column width. Hover (400 ms) or keyboard focus shows the full
 * text in a popover. Double-click edits: Enter saves, Shift+Enter adds a line, Escape cancels.
 */
export function CommentCell({ comment, trackTitle, onSave }: Props) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const [popover, setPopover] = useState<DOMRect | null>(null);
  const anchor = useRef<HTMLButtonElement>(null);
  const showTimer = useRef<number>(undefined);
  const hideTimer = useRef<number>(undefined);
  const textarea = useRef<HTMLTextAreaElement>(null);

  useEffect(() => () => {
    clearTimeout(showTimer.current);
    clearTimeout(hideTimer.current);
  }, []);

  const scheduleShow = () => {
    if (!comment || editing) return;
    clearTimeout(hideTimer.current);
    clearTimeout(showTimer.current);
    showTimer.current = window.setTimeout(() => {
      if (anchor.current) setPopover(anchor.current.getBoundingClientRect());
    }, HOVER_DELAY);
  };
  const scheduleHide = () => {
    clearTimeout(showTimer.current);
    hideTimer.current = window.setTimeout(() => setPopover(null), HIDE_DELAY);
  };

  const startEdit = () => {
    clearTimeout(showTimer.current);
    setPopover(null);
    setDraft(comment ?? "");
    setEditing(true);
  };

  const finish = async (save: boolean) => {
    if (!editing) return;
    setEditing(false);
    if (save && draft !== (comment ?? "")) await onSave(draft);
    anchor.current?.focus();
  };

  // Grow with the text.
  useLayoutEffect(() => {
    const el = textarea.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
  }, [draft, editing]);

  useEffect(() => {
    if (editing && textarea.current) {
      const el = textarea.current;
      el.focus();
      el.setSelectionRange(el.value.length, el.value.length);
    }
  }, [editing]);

  if (editing) {
    return (
      <textarea
        ref={textarea}
        className="comment-editor"
        aria-label={t.comment.editLabel(trackTitle)}
        value={draft}
        rows={1}
        onChange={(e) => setDraft(e.target.value)}
        onClick={(e) => e.stopPropagation()}
        onDoubleClick={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter" && !e.shiftKey) {
            e.preventDefault();
            finish(true);
          } else if (e.key === "Escape") {
            e.preventDefault();
            finish(false);
          }
        }}
        onBlur={() => finish(true)}
      />
    );
  }

  return (
    <>
      <button
        ref={anchor}
        className={`comment-cell${comment ? "" : " empty"}`}
        aria-label={comment ? t.comment.cellLabel(comment) : t.comment.addLabel}
        onMouseEnter={scheduleShow}
        onMouseLeave={scheduleHide}
        onFocus={scheduleShow}
        onBlur={scheduleHide}
        onDoubleClick={(e) => {
          e.stopPropagation();
          startEdit();
        }}
        onKeyDown={(e) => {
          if (e.key === "F2" || (e.key === "Enter" && !comment)) {
            e.preventDefault();
            startEdit();
          } else if (e.key === "Escape") setPopover(null);
        }}
      >
        {comment ?? t.comment.add}
      </button>
      {popover &&
        comment &&
        createPortal(
          <div
            role="tooltip"
            className="comment-popover"
            style={popoverPosition(popover)}
            onMouseEnter={() => clearTimeout(hideTimer.current)}
            onMouseLeave={scheduleHide}
          >
            {comment}
            <div className="comment-popover-hint">{t.comment.hint}</div>
          </div>,
          modalRoot(),
        )}
    </>
  );
}

const POPOVER_WIDTH = 360;
const POPOVER_MAX_HEIGHT = 240;

/** Below the cell, flipped above when there is no room; kept inside the window. */
function popoverPosition(r: DOMRect): CSSProperties {
  const left = Math.max(8, Math.min(r.left - 8, window.innerWidth - POPOVER_WIDTH - 8));
  const below = window.innerHeight - r.bottom > POPOVER_MAX_HEIGHT + 16;
  return below ? { left, top: r.bottom + 4 } : { left, bottom: window.innerHeight - r.top + 4 };
}
