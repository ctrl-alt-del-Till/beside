/**
 * Play button face: a small record whose label carries the play/pause symbol. Sheen and label
 * mark turn at 33⅓ rpm while playing and stop where they are on pause; the symbol stays upright.
 */
export function VinylIcon({ playing }: { playing: boolean }) {
  return (
    <svg width="36" height="36" viewBox="0 0 36 36" fill="none" aria-hidden="true" className="vinyl-icon">
      <circle cx="18" cy="18" r="18" fill="#0c0c0e" />
      <circle cx="18" cy="18" r="17.5" className="vinyl-edge" strokeWidth="1" />
      <g className={`vinyl-spin${playing ? "" : " paused"}`}>
        <circle cx="18" cy="18" r="15" stroke="var(--text)" strokeOpacity="0.09" strokeWidth="0.7" />
        <circle cx="18" cy="18" r="12.5" stroke="var(--text)" strokeOpacity="0.09" strokeWidth="0.7" />
        <path d="M8.4 9.6 A13.8 13.8 0 0 1 15.6 4.4" stroke="var(--text)" strokeOpacity="0.45" strokeWidth="1.2" strokeLinecap="round" />
        <circle cx="18" cy="18" r="8.5" fill="var(--accent)" />
        <circle cx="18" cy="11.2" r="0.9" fill="var(--bg)" fillOpacity="0.55" />
      </g>
      {playing ? (
        <>
          <rect x="14.5" y="14" width="2.6" height="8" rx="0.8" fill="var(--bg)" />
          <rect x="18.9" y="14" width="2.6" height="8" rx="0.8" fill="var(--bg)" />
        </>
      ) : (
        <path d="M15.5 14 L22.5 18 L15.5 22 Z" fill="var(--bg)" />
      )}
    </svg>
  );
}
