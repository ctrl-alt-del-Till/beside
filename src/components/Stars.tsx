import { t } from "../i18n";
import { useId } from "react";

const STAR = "M12 2.5l2.9 6.2 6.6.7-5 4.5 1.4 6.6L12 17.2l-5.9 3.3 1.4-6.6-5-4.5 6.6-.7z";

interface RatingProps {
  value: number;
  label: string;
  onRate: (stars: number) => void;
  size?: number;
  className?: string;
}

/** Five clickable stars. Clicking the set star clears the rating (handled by the backend). */
export function StarRating({ value, label, onRate, size = 16, className }: RatingProps) {
  return (
    <div className={`stars${className ? ` ${className}` : ""}`} role="group" aria-label={t.stars.group(label)}>
      {[1, 2, 3, 4, 5].map((v) => (
        <button
          key={v}
          className={`star${v <= value ? " on" : ""}`}
          aria-label={t.stars.star(v, v === value)}
          aria-pressed={v <= value}
          onClick={(e) => {
            e.stopPropagation();
            onRate(v);
          }}
          onDoubleClick={(e) => e.stopPropagation()}
        >
          <svg aria-hidden="true" width={size} height={size} viewBox="0 0 24 24" fill="currentColor">
            <path d={STAR} />
          </svg>
        </button>
      ))}
    </div>
  );
}

/** Read-only stars in half steps. */
export function HalfStars({ value, size = 22 }: { value: number; size?: number }) {
  const id = useId();
  return (
    <div className="half-stars" aria-hidden="true">
      {[1, 2, 3, 4, 5].map((v) => {
        const fill = value >= v ? "var(--accent)" : value === v - 0.5 ? `url(#${CSS.escape(id)}-half)` : "#4A4A52";
        return (
          <svg key={v} width={size} height={size} viewBox="0 0 24 24">
            {v === 1 && (
              <defs>
                <linearGradient id={`${id}-half`}>
                  <stop offset="50%" stopColor="var(--accent)" />
                  <stop offset="50%" stopColor="#4A4A52" />
                </linearGradient>
              </defs>
            )}
            <path d={STAR} fill={fill} />
          </svg>
        );
      })}
    </div>
  );
}
