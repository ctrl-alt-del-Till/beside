/** The BeSide mark: a record sliding out of its sleeve, B on the sleeve. Follows the accent colour. */
export function Logo({ size = 24 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" fill="none" aria-hidden="true" className="logo">
      <circle cx="40" cy="32" r="20" fill="var(--accent)" />
      <circle cx="40" cy="32" r="15.5" stroke="var(--bg)" strokeOpacity="0.3" strokeWidth="1.5" />
      <circle cx="40" cy="32" r="5" fill="var(--bg)" />
      <rect x="5" y="10" width="37" height="44" rx="3" fill="var(--text)" />
      <path
        d="M17 21 L17 43 M17 21 L24 21 C30 21 30 31.5 24 31.5 L17 31.5 M24 31.5 C31 31.5 31 43 24 43 L17 43"
        stroke="var(--bg)"
        strokeWidth="4"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}
