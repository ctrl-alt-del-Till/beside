import { invoke } from "@tauri-apps/api/core";

/** Emergency copies of the library database (src-tauri/src/db_backup.rs). */
export interface DbBackup {
  path: string;
  /** auto: every 7 days; update: before a schema upgrade; restore: the database a restore replaced. */
  kind: "auto" | "update" | "restore";
  version: number;
  /** Unix time in ms. */
  created: number;
  bytes: number;
}

export const dbBackups = () => invoke<DbBackup[]>("db_backups");
export const dbBackupNow = () => invoke("db_backup_now");
export const dbBackupSave = (path: string) => invoke("db_backup_save", { path });
/** Puts the copy in place for the next start; restart the app afterwards. */
export const dbBackupRestore = (path: string) => invoke("db_backup_restore", { path });
export const dbBackupsReveal = () => invoke("db_backups_reveal");
