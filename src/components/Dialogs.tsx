import { t } from "../i18n";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { modalRoot } from "../lib/modal";

export interface DialogButton {
  label: string;
  primary?: boolean;
  danger?: boolean;
  onClick: () => void;
}

/** Small modal with a message and buttons; Escape or a click outside cancels. */
export function ConfirmDialog({ title, children, buttons, onCancel }: { title: string; children: ReactNode; buttons: DialogButton[]; onCancel: () => void }) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onCancel();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onCancel]);
  return createPortal(
    <div className="modal-backdrop" onMouseDown={onCancel}>
      <div className="confirm" role="alertdialog" aria-label={title} onMouseDown={(e) => e.stopPropagation()}>
        <h2>{title}</h2>
        <div className="confirm-body">{children}</div>
        <div className="confirm-buttons">
          {buttons.map((b, i) => (
            <button
              key={b.label}
              autoFocus={i === buttons.length - 1}
              className={`btn${b.primary ? " primary" : ""}${b.danger ? " danger" : ""}`}
              onClick={b.onClick}
            >
              {b.label}
            </button>
          ))}
        </div>
      </div>
    </div>,
    modalRoot(),
  );
}

/** Asks for a name (new playlist, rename, new folder). */
export function NameDialog({ title, initial = "", confirmLabel, onConfirm, onCancel }: { title: string; initial?: string; confirmLabel: string; onConfirm: (name: string) => void; onCancel: () => void }) {
  const [name, setName] = useState(initial);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.select(), []);
  return createPortal(
    <div className="modal-backdrop" onMouseDown={onCancel}>
      <form
        className="confirm"
        onMouseDown={(e) => e.stopPropagation()}
        onSubmit={(e) => {
          e.preventDefault();
          onConfirm(name);
        }}
      >
        <h2>{title}</h2>
        <input
          ref={input}
          className="picker-input"
          value={name}
          autoFocus
          onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => e.key === "Escape" && onCancel()}
        />
        <div className="confirm-buttons">
          <button type="button" className="btn" onClick={onCancel}>
            {t.common.cancel}
          </button>
          <button type="submit" className="btn primary">
            {confirmLabel}
          </button>
        </div>
      </form>
    </div>,
    modalRoot(),
  );
}

/** Short message at the bottom of the window. */
export function Toast({ message }: { message: string }) {
  return createPortal(<div className="toast" role="status">{message}</div>, modalRoot());
}
