/** Drag & drop inside the app. The payload is kept here because browsers hide drag data until the drop. */
export type DragPayload =
  | { kind: "tracks"; trackIds: number[]; itemIds?: number[]; playlistId?: number; label: string }
  | { kind: "album"; albumId: number; label: string }
  | { kind: "playlist"; playlistId: number; label: string };

const MIME = "application/x-musikplayer";
let current: DragPayload | null = null;

export function startDrag(e: React.DragEvent, payload: DragPayload) {
  current = payload;
  e.dataTransfer.effectAllowed = "copyMove";
  e.dataTransfer.setData(MIME, payload.kind);
  e.dataTransfer.setData("text/plain", payload.label);
  // A small label instead of a ghost image of the whole row.
  const ghost = document.createElement("div");
  ghost.className = "drag-ghost";
  ghost.textContent = payload.label;
  document.body.appendChild(ghost);
  e.dataTransfer.setDragImage(ghost, 12, 12);
  requestAnimationFrame(() => ghost.remove());
}

export function endDrag() {
  current = null;
}

export function currentDrag(e: React.DragEvent): DragPayload | null {
  return e.dataTransfer.types.includes(MIME) ? current : null;
}
