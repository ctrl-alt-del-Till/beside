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
 * For a modal `<dialog>`'s `onCancel`: Escape closes only the overlay on top of it (which handles
 * Escape itself), not the dialog underneath.
 */
export function keepOpenWhileOverlay(e: { currentTarget: HTMLElement; preventDefault: () => void }) {
  if (e.currentTarget.querySelector(".modal-backdrop, .menu")) e.preventDefault();
}
