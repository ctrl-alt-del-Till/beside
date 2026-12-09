import { formatTime } from "../lib/player";
import { formatWhen, isLossless, qualityText, type TrackRow } from "../lib/views";

export function TrackDetail({ track }: { track: TrackRow }) {
  const facts: [string, string][] = [
    ["Künstler", track.artist],
    ["Album", track.album || "–"],
    ["Dauer", formatTime(track.durationMs)],
    ["Genre", track.genre ?? "–"],
    ["Qualität", [track.format, qualityText(track), track.bitDepth ? `${track.bitDepth} bit` : ""].filter(Boolean).join(" · ")],
  ];
  if (track.year) facts.push(["Jahr", String(track.year)]);
  if (track.bpm) facts.push(["BPM", String(Math.round(track.bpm))]);
  if (track.musicalKey) facts.push(["Tonart", track.musicalKey]);
  facts.push(["Gespielt", track.playCount ? `${track.playCount}× · zuletzt ${formatWhen(track.lastPlayed)}` : "noch nie"]);
  facts.push(["Hinzugefügt", formatWhen(track.addedAt)]);
  return (
    <aside className="track-detail" aria-label="Details zum ausgewählten Titel">
      <div className="track-detail-title">{track.title}</div>
      <dl>
        {facts.map(([k, v]) => (
          <div key={k}>
            <dt>{k}</dt>
            <dd className={k === "Qualität" && isLossless(track.format) ? "lossless-text" : undefined}>{v}</dd>
          </div>
        ))}
      </dl>
      <div className="track-detail-label">Kommentar</div>
      <div className={`track-detail-comment${track.comment ? "" : " empty"}`}>
        {track.comment ?? "Kein Kommentar. Doppelklick auf die Kommentarspalte, um einen hinzuzufügen."}
      </div>
      <div className="track-detail-label">Datei</div>
      <div className="track-detail-path">{track.path}</div>
    </aside>
  );
}
