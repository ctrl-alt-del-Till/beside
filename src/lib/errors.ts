import { t } from "../i18n";

/**
 * Turns an error from the backend into text for the UI. The backend sends user-facing errors as
 * "err:<code>" or "err:<code>:<detail>" (several details separated by U+001F), see src-tauri/src/errors.rs.
 * Such a code may also come at the end of a longer message ("file.mp3: err:…"). Anything else is
 * shown as it is.
 */
export function errorText(e: unknown): string {
  const raw = e instanceof Error ? e.message : String(e);
  const at = raw.indexOf("err:");
  if (at < 0) return raw;
  return raw.slice(0, at) + translate(raw.slice(at + 4));
}

function translate(coded: string): string {
  const m = /^([a-z_.]+)(?::([\s\S]*))?$/.exec(coded);
  if (!m) return `err:${coded}`;
  const [, code, detail = ""] = m;
  const fn = (t.errors as Record<string, (...args: string[]) => string>)[code];
  if (!fn) return detail ? `${code}: ${detail}` : code;
  // A detail may itself carry a code (e.g. "now playing" failed because of a Last.fm error).
  const args = detail.split("\u001f").map((d) => (d.startsWith("err:") ? translate(d.slice(4)) : d));
  return fn(...args);
}
