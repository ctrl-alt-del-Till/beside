import { t } from "../i18n";
import { invoke } from "@tauri-apps/api/core";
import type { SearchFilters } from "./search";

export type Field =
  | "search" | "title" | "artist" | "album" | "genre" | "comment" | "composer" | "key" | "format"
  | "year" | "bpm" | "danceability" | "rating" | "playCount" | "skipCount" | "duration" | "bitDepth" | "sampleRate" | "lastPlayed" | "addedAt";
export type Op =
  | "is" | "isNot" | "contains" | "notContains" | "startsWith"
  | "greater" | "less" | "between" | "inLastDays" | "notInLastDays" | "never";

export interface Rule {
  type: "rule";
  field: Field;
  op: Op;
  value: string;
  value2: string;
}
export interface Group {
  type: "group";
  match: "all" | "any";
  rules: Node[];
}
export type Node = Rule | Group;

export type LimitUnit = "songs" | "minutes" | "hours";
export type Sort =
  | "artist" | "title" | "album" | "random" | "addedDesc" | "playsDesc"
  | "ratingDesc" | "lastPlayedDesc" | "yearDesc" | "bpmAsc";

export interface SmartRules {
  root: Group;
  limit: { value: number; unit: LimitUnit } | null;
  sort: Sort;
  seed: number;
}

export interface Preview {
  count: number;
  durationMs: number;
}

export const smartPreview = (rules: SmartRules) => invoke<Preview>("smart_preview", { rules });
export const smartCreate = (name: string, rules: SmartRules, folderId: number | null = null) =>
  invoke<number>("smart_create", { name, rules, folderId });
export const smartUpdate = (id: number, name: string, rules: SmartRules) => invoke("smart_update", { id, name, rules });

type Kind = "search" | "text" | "number" | "rating" | "date";

export const FIELDS: { id: Field; label: string; kind: Kind }[] = [
  { id: "search", label: t.smart.fields.anyField, kind: "search" },
  { id: "title", label: t.columns.title, kind: "text" },
  { id: "artist", label: t.columns.artist, kind: "text" },
  { id: "album", label: t.columns.album, kind: "text" },
  { id: "genre", label: t.columns.genre, kind: "text" },
  { id: "comment", label: t.columns.comment, kind: "text" },
  { id: "composer", label: t.smart.fields.composer, kind: "text" },
  { id: "year", label: t.columns.year, kind: "number" },
  { id: "bpm", label: t.columns.bpm, kind: "number" },
  { id: "key", label: t.columns.key, kind: "text" },
  { id: "danceability", label: t.columns.dance, kind: "number" },
  { id: "rating", label: t.columns.rating, kind: "rating" },
  { id: "playCount", label: t.columns.plays, kind: "number" },
  { id: "skipCount", label: t.smart.fields.skips, kind: "number" },
  { id: "lastPlayed", label: t.columns.lastPlayed, kind: "date" },
  { id: "addedAt", label: t.columns.added, kind: "date" },
  { id: "format", label: t.smart.fields.format, kind: "text" },
  { id: "duration", label: t.smart.fields.durationMin, kind: "number" },
  { id: "bitDepth", label: t.smart.fields.bitDepth, kind: "number" },
  { id: "sampleRate", label: t.smart.fields.sampleRateKhz, kind: "number" },
];

export const OP_LABELS: Record<Op, string> = t.smart.ops;

export function opsFor(field: Field): Op[] {
  const kind = FIELDS.find((f) => f.id === field)!.kind;
  switch (kind) {
    case "search":
      return ["contains", "notContains"];
    case "text":
      return ["contains", "notContains", "is", "isNot", "startsWith"];
    case "rating":
      return ["is", "isNot", "greater", "less", "between"];
    case "number":
      return field === "playCount" ? ["is", "isNot", "greater", "less", "between", "never"] : ["is", "isNot", "greater", "less", "between"];
    case "date":
      return field === "lastPlayed" ? ["inLastDays", "notInLastDays", "never"] : ["inLastDays", "notInLastDays"];
  }
}

export const fieldKind = (field: Field): Kind => FIELDS.find((f) => f.id === field)!.kind;

export const SORTS: { id: Sort; label: string }[] = [
  { id: "artist", label: t.smart.sorts.artist },
  { id: "title", label: t.smart.sorts.title },
  { id: "album", label: t.smart.sorts.album },
  { id: "random", label: t.smart.sorts.random },
  { id: "addedDesc", label: t.smart.sorts.addedDesc },
  { id: "playsDesc", label: t.smart.sorts.playsDesc },
  { id: "ratingDesc", label: t.smart.sorts.ratingDesc },
  { id: "lastPlayedDesc", label: t.smart.sorts.lastPlayedDesc },
  { id: "yearDesc", label: t.smart.sorts.yearDesc },
  { id: "bpmAsc", label: t.smart.sorts.bpmAsc },
];

export const rule = (field: Field, op: Op, value = "", value2 = ""): Rule => ({ type: "rule", field, op, value, value2 });
export const group = (match: "all" | "any", rules: Node[]): Group => ({ type: "group", match, rules });
export const newSeed = () => Math.floor(Math.random() * 2 ** 31);

export function emptyRules(): SmartRules {
  return { root: group("all", [rule("rating", "greater", "3")]), limit: null, sort: "artist", seed: newSeed() };
}

export const TEMPLATES: { name: string; rules: () => SmartRules }[] = [
  { name: t.smart.templates.fourStars, rules: () => ({ root: group("all", [rule("rating", "greater", "3")]), limit: null, sort: "ratingDesc", seed: newSeed() }) },
  { name: t.smart.templates.neverPlayed, rules: () => ({ root: group("all", [rule("lastPlayed", "never")]), limit: null, sort: "addedDesc", seed: newSeed() }) },
  { name: t.smart.templates.commentContains, rules: () => ({ root: group("all", [rule("comment", "contains", "")]), limit: null, sort: "artist", seed: newSeed() }) },
  {
    name: t.smart.templates.bpmHouse,
    rules: () => ({
      root: group("all", [rule("bpm", "between", "120", "128"), rule("genre", "is", "House"), rule("lastPlayed", "never")]),
      limit: null,
      sort: "bpmAsc",
      seed: newSeed(),
    }),
  },
  { name: t.smart.templates.recentlyAdded, rules: () => ({ root: group("all", [rule("addedAt", "inLastDays", "30")]), limit: { value: 100, unit: "songs" }, sort: "addedDesc", seed: newSeed() }) },
  { name: t.smart.templates.mostPlayed, rules: () => ({ root: group("all", [rule("playCount", "greater", "0")]), limit: { value: 50, unit: "songs" }, sort: "playsDesc", seed: newSeed() }) },
  { name: t.smart.templates.random2h, rules: () => ({ root: group("all", [rule("rating", "greater", "3")]), limit: { value: 2, unit: "hours" }, sort: "random", seed: newSeed() }) },
  // Orange and green as on the sample rate LED of common DACs (e.g. FiiO): PCM above 48 kHz and DSD.
  {
    name: t.smart.templates.hiResOrange,
    rules: () => ({
      root: group("all", [group("any", ["FLAC", "ALAC", "WAV"].map((v) => rule("format", "is", v))), rule("sampleRate", "greater", "48")]),
      limit: null,
      sort: "artist",
      seed: newSeed(),
    }),
  },
  { name: t.smart.templates.hiResGreen, rules: () => ({ root: group("any", ["DSF", "DFF"].map((v) => rule("format", "is", v))), limit: null, sort: "artist", seed: newSeed() }) },
];

/** The current search (text + chips) as rules, for "Als Smart-Playlist speichern". */
export function rulesFromSearch(query: string, f: SearchFilters): SmartRules {
  const rules: Node[] = [];
  if (query.trim()) rules.push(rule("search", "contains", query.trim()));
  const anyOf = (field: Field, values: string[]) => {
    if (values.length === 1) rules.push(rule(field, "is", values[0]));
    else if (values.length > 1) rules.push(group("any", values.map((v) => rule(field, "is", v))));
  };
  anyOf("genre", f.genres);
  anyOf("format", f.formats);
  anyOf("key", f.keys);
  if (f.minRating !== null) rules.push(rule("rating", "greater", String(f.minRating - 1)));
  if (f.bpmMin !== null || f.bpmMax !== null) rules.push(rule("bpm", "between", String(f.bpmMin ?? 0), String(f.bpmMax ?? 999)));
  if (f.hiRes)
    rules.push(
      group("all", [
        group("any", ["FLAC", "ALAC", "WAV", "DSF", "DFF"].map((v) => rule("format", "is", v))),
        group("any", [rule("bitDepth", "greater", "23"), rule("sampleRate", "greater", "48")]),
      ]),
    );
  return { root: group("all", rules), limit: null, sort: "artist", seed: newSeed() };
}

export function nameFromSearch(query: string, f: SearchFilters): string {
  const parts = [query.trim(), ...f.genres, ...f.formats, ...f.keys];
  if (f.minRating) parts.push(t.smart.minStars(f.minRating));
  if (f.hiRes) parts.push(t.quality.hiRes);
  if (f.bpmMin !== null || f.bpmMax !== null) parts.push(`${f.bpmMin ?? ""}–${f.bpmMax ?? ""} BPM`);
  return parts.filter(Boolean).join(" · ") || t.smart.defaultName;
}
