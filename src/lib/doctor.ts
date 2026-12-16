import { invoke } from "@tauri-apps/api/core";
import type { EditResult } from "./views";
import type { TagChanges } from "./views";

export type FindingKind = "mojibake" | "splitAlbum" | "compilation" | "years" | "trackNumbers" | "noCover";

export interface FieldFix {
  field: string;
  old: string;
  new: string;
  /** Fills an empty field: preselected. */
  fillsEmpty: boolean;
}

export interface TrackFix {
  trackId: number;
  file: string;
  fixes: FieldFix[];
}

export interface Finding {
  id: string;
  kind: FindingKind;
  title: string;
  subtitle: string;
  albumId: number | null;
  details: string[];
  tracks: TrackFix[];
  trackIds: number[];
  /** The file (one track) or the folder the tracks share. */
  path: string;
}

export interface DoctorReport {
  findings: Finding[];
  ignored: number;
}

export const doctorExamine = () => invoke<DoctorReport>("doctor_examine");
export const doctorCount = () => invoke<number>("doctor_count");
export const doctorIgnore = (finding: string) => invoke("doctor_ignore", { finding });
export const doctorUnignoreAll = () => invoke("doctor_unignore_all");
export const doctorApply = (label: string, items: { trackId: number; changes: TagChanges }[]) =>
  invoke<EditResult>("doctor_apply", { label, items });

// ---------- write history ----------

export interface BatchInfo {
  id: number;
  /** edit, discogs, cover, lyrics, doctor */
  source: string;
  label: string;
  createdAt: number;
  undoneAt: number | null;
  /** Backups deleted: cannot be undone any more. */
  pruned: boolean;
  files: number;
}

export interface HistoryOverview {
  batches: BatchInfo[];
  backupBytes: number;
  keepDays: number;
  /** Size limit in GB, 0 = no backups kept. */
  maxGb: number;
}

export interface UndoResult {
  restored: number;
  conflicts: string[];
  failed: string[];
}

export const tagHistory = () => invoke<HistoryOverview>("tag_history");
export const tagHistoryFiles = (batchId: number) => invoke<{ path: string; summary: string }[]>("tag_history_files", { batchId });
export const tagUndo = (batchId: number, force: boolean) => invoke<UndoResult>("tag_undo", { batchId, force });
export const tagBackupsClear = () => invoke("tag_backups_clear");
export const tagBackupLimitSet = (gb: number) => invoke("tag_backup_limit_set", { gb });
export const BACKUP_LIMITS = [0, 1, 2, 4, 8, 10];
