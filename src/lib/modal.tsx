import { useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";

/**
 * Where overlays (dialogs, menus, toasts) are rendered. A modal `<dialog>` (settings, about) sits in
 * the browser's top layer and makes everything outside it inert: an overlay portalled into
 * `document.body` would open *behind* it and could not be clicked. So overlays go into the topmost
 * open modal dialog, or into the body when none is open.
 */
export function modalRoot(): HTMLElement {
  const open = document.querySelectorAll<HTMLDialogElement>("dialog[open]");
  return open.length ? open[open.length - 1] : document.body;
}

/**
 * Portal into `modalRoot()`, chosen once when it mounts. Chosen anew on every render, the overlay
 * would move into a modal dialog opened later from inside it (spectrogram, lyrics search), and
 * React would rebuild it there, closing that dialog again.
 */
export function Portal({ children }: { children: ReactNode }) {
  const root = useRef<HTMLElement | null>(null);
  // Only if that dialog has closed since (e.g. a toast outliving the settings): back to what is open now.
  const gone = root.current && (!root.current.isConnected || (root.current instanceof HTMLDialogElement && !root.current.open));
  if (!root.current || gone) root.current = modalRoot();
  return createPortal(children, root.current);
}

/**
 * For a modal `<dialog>`'s `onCancel`: Escape closes only the overlay on top of it (which handles
 * Escape itself), not the dialog underneath.
 */
export function keepOpenWhileOverlay(e: { currentTarget: HTMLElement; preventDefault: () => void }) {
  if (e.currentTarget.querySelector(".modal-backdrop, .menu")) e.preventDefault();
}
