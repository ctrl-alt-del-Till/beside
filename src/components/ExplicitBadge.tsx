import { t } from "../i18n";

/** Small "E" next to a title for explicit lyrics, as in Apple Music. */
export function ExplicitBadge({ explicit }: { explicit?: boolean }) {
  if (!explicit) return null;
  return (
    <span className="explicit-badge" title={t.tracks.explicit} aria-label={t.tracks.explicit} role="img">
      E
    </span>
  );
}
