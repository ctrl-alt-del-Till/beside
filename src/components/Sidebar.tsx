import { locale, t } from "../i18n";
import { ChevronDown, ChevronRight, FileDown, Folder, FolderPlus, ListMusic, Pin, Plus, Search, Sparkles, X } from "lucide-react";
import { useMemo, useState, type ReactNode } from "react";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  createFolder,
  createPlaylist,
  deleteFolder,
  deletePlaylist,
  exportM3u,
  exportSerato,
  importM3u,
  moveFolder,
  movePlaylist,
  renameFolder,
  renamePlaylist,
  setFolderCollapsed,
  setPlaylistPinned,
  type FolderInfo,
  type PlaylistInfo,
  type PlaylistTree,
} from "../lib/playlists";
import { LIBRARY_VIEWS, type ViewId } from "../views";
import { useApp } from "../lib/app";
import { currentDrag, endDrag, startDrag } from "../lib/dnd";
import { albumTrackIds } from "../lib/playlists";
import { ConfirmDialog, NameDialog } from "./Dialogs";
import { Menu } from "./Menu";
import { errorText } from "../lib/errors";

interface Props {
  active: ViewId | null;
  onSelect: (view: ViewId) => void;
  tree: PlaylistTree;
  activePlaylistId: number | null;
  onOpenPlaylist: (id: number) => void;
  onPlaylistsChanged: () => void;
  footer?: ReactNode;
  /** Duplicate groups; the "Duplicates" entry shows only when there are some. */
  duplicateCount?: number;
  /** Library Doctor findings (the entry shows only with some). */
  doctorCount?: number;
}

type MenuState =
  | { kind: "playlist"; p: PlaylistInfo; x: number; y: number }
  | { kind: "folder"; f: FolderInfo; x: number; y: number }
  | { kind: "move"; p: PlaylistInfo; x: number; y: number }
  | { kind: "move-folder"; f: FolderInfo; x: number; y: number }
  | { kind: "new"; x: number; y: number };

type DialogState =
  | { kind: "new-playlist"; folderId: number | null }
  | { kind: "new-folder"; parentId: number | null }
  | { kind: "rename-playlist"; p: PlaylistInfo }
  | { kind: "rename-folder"; f: FolderInfo }
  | { kind: "delete-playlist"; p: PlaylistInfo }
  | { kind: "delete-folder"; f: FolderInfo }
  /** Result of an import/export that left something out: a text and the list of what. */
  | { kind: "report"; title: string; text: string; items: string[] };

export function Sidebar({ active, onSelect, tree, activePlaylistId, onOpenPlaylist, onPlaylistsChanged, footer, duplicateCount = 0, doctorCount = 0 }: Props) {
  const [filter, setFilter] = useState("");
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [dialog, setDialog] = useState<DialogState | null>(null);
  const [dropTarget, setDropTarget] = useState<string | null>(null);
  const app = useApp();

  /** Drop handling shared by playlist rows, folder rows and the "Playlists" heading. */
  const dropProps = (target: string, accept: (e: React.DragEvent) => "copy" | "move" | null, onDrop: (e: React.DragEvent) => void) => ({
    onDragOver: (e: React.DragEvent) => {
      const effect = accept(e);
      if (!effect) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = effect;
      if (dropTarget !== target) setDropTarget(target);
    },
    onDragLeave: (e: React.DragEvent) => {
      if (!e.currentTarget.contains(e.relatedTarget as Node)) setDropTarget((t) => (t === target ? null : t));
    },
    onDrop: (e: React.DragEvent) => {
      setDropTarget(null);
      if (!accept(e)) return;
      e.preventDefault();
      onDrop(e);
      endDrag();
    },
  });

  const pinned = tree.playlists.filter((p) => p.pinned);
  const f = filter.trim().toLowerCase();
  const matches = useMemo(
    () => (f ? tree.playlists.filter((p) => p.name.toLowerCase().includes(f)).sort((a, b) => a.name.localeCompare(b.name, "de")) : []),
    [tree.playlists, f],
  );

  const run = async (action: Promise<unknown>) => {
    await action;
    onPlaylistsChanged();
  };

  const importPlaylist = async (folderId: number | null) => {
    const path = await open({ multiple: false, title: t.sidebar.pickM3u, filters: [{ name: t.sidebar.m3uFilter, extensions: ["m3u8", "m3u"] }] });
    if (typeof path !== "string") return;
    try {
      const r = await importM3u(path, folderId);
      onPlaylistsChanged();
      onOpenPlaylist(r.playlistId);
      if (r.missing.length) {
        setDialog({ kind: "report", title: t.sidebar.importReportTitle, text: t.sidebar.importReport(r.name, r.added, r.missing.length), items: r.missing });
      } else {
        app.toast(t.sidebar.imported(r.name, r.added));
      }
    } catch (e) {
      app.toast(errorText(e));
    }
  };

  const exportPlaylistM3u = async (p: PlaylistInfo) => {
    const path = await save({ title: t.sidebar.exportM3u, defaultPath: `${p.name.replace(/[\\/:*?"<>|]/g, "_")}.m3u8`, filters: [{ name: t.sidebar.m3uFilter, extensions: ["m3u8", "m3u"] }] });
    if (!path) return;
    try {
      const r = await exportM3u(p.id, path);
      app.toast(t.sidebar.exported(r.written));
    } catch (e) {
      app.toast(errorText(e));
    }
  };

  const exportPlaylistSerato = async (p: PlaylistInfo) => {
    const dir = await open({ directory: true, multiple: false, title: t.sidebar.pickSerato });
    if (typeof dir !== "string") return;
    try {
      const r = await exportSerato(p.id, dir);
      if (r.skipped.length) {
        setDialog({ kind: "report", title: t.sidebar.seratoReportTitle, text: t.sidebar.seratoReport(r.written, r.skipped.length), items: r.skipped });
      } else {
        app.toast(t.sidebar.exportedSerato(r.written));
      }
    } catch (e) {
      app.toast(errorText(e));
    }
  };

  const playlistRow = (p: PlaylistInfo, depth = 0) => (
    <button
      key={p.id}
      className={`nav-item playlist-item${activePlaylistId === p.id ? " active" : ""}${dropTarget === `p${p.id}` ? " drop-target" : ""}`}
      style={{ paddingLeft: 12 + depth * 16 }}
      data-playlist-id={p.id}
      draggable
      onDragStart={(e) => startDrag(e, { kind: "playlist", playlistId: p.id, label: p.name })}
      onDragEnd={endDrag}
      {...dropProps(
        `p${p.id}`,
        (e) => {
          const d = currentDrag(e);
          if ((d?.kind === "tracks" || d?.kind === "album") && !p.smart) return "copy";
          if (d?.kind === "playlist" && d.playlistId !== p.id) return "move";
          return null;
        },
        async (e) => {
          const d = currentDrag(e);
          if (d?.kind === "tracks") app.addToPlaylistDirect(p.id, d.trackIds);
          else if (d?.kind === "album") app.addToPlaylistDirect(p.id, await albumTrackIds(d.albumId));
          // A playlist dropped on another one goes right before it, in the same folder.
          else if (d?.kind === "playlist") run(movePlaylist(d.playlistId, p.folderId, p.id));
        },
      )}
      onClick={() => onOpenPlaylist(p.id)}
      onContextMenu={(e) => {
        e.preventDefault();
        setMenu({ kind: "playlist", p, x: e.clientX, y: e.clientY });
      }}
      title={`${p.name} · ${t.count.tracks(p.trackCount)}`}
    >
      {p.smart ? <Sparkles size={16} /> : <ListMusic size={16} />}
      <span className="nav-label">{p.name}</span>
      <span className="count-badge" aria-label={t.count.tracks(p.trackCount)}>
        {p.trackCount.toLocaleString(locale)}
      </span>
      {p.pinned && <Pin size={12} className="pin-mark" />}
    </button>
  );

  const renderFolder = (folder: FolderInfo, depth: number): ReactNode => {
    const childFolders = tree.folders.filter((x) => x.parentId === folder.id);
    const childPlaylists = tree.playlists.filter((p) => p.folderId === folder.id);
    return (
      <div key={`f${folder.id}`}>
        <button
          className={`nav-item folder-item${dropTarget === `f${folder.id}` ? " drop-target" : ""}`}
          style={{ paddingLeft: 12 + depth * 16 }}
          {...dropProps(
            `f${folder.id}`,
            (e) => (currentDrag(e)?.kind === "playlist" ? "move" : null),
            (e) => {
              const d = currentDrag(e);
              if (d?.kind === "playlist") run(movePlaylist(d.playlistId, folder.id));
            },
          )}
          onClick={() => run(setFolderCollapsed(folder.id, !folder.collapsed))}
          onContextMenu={(e) => {
            e.preventDefault();
            setMenu({ kind: "folder", f: folder, x: e.clientX, y: e.clientY });
          }}
          aria-expanded={!folder.collapsed}
        >
          {folder.collapsed ? <ChevronRight size={14} /> : <ChevronDown size={14} />}
          <Folder size={16} />
          <span className="nav-label">{folder.name}</span>
        </button>
        {!folder.collapsed && (
          <>
            {childFolders.map((cf) => renderFolder(cf, depth + 1))}
            {childPlaylists.map((p) => playlistRow(p, depth + 1))}
            {childFolders.length === 0 && childPlaylists.length === 0 && (
              <div className="sidebar-empty" style={{ paddingLeft: 28 + depth * 16 }}>{t.sidebar.empty}</div>
            )}
          </>
        )}
      </div>
    );
  };

  const rootFolders = tree.folders.filter((x) => x.parentId === null);
  const rootPlaylists = tree.playlists.filter((p) => p.folderId === null);

  return (
    <nav className="sidebar">
      <div className="sidebar-section">
        <div className="sidebar-heading">{t.sidebar.library}</div>
        {LIBRARY_VIEWS.filter((v) => !v.optional || active === v.id || (v.id === "duplicates" ? duplicateCount : doctorCount) > 0).map(({ id, icon: Icon }) => (
          <button key={id} className={`nav-item${active === id ? " active" : ""}`} onClick={() => onSelect(id)}>
            <Icon size={18} />
            <span>{t.views[id].label}</span>
            {id === "duplicates" && duplicateCount > 0 && <span className="nav-badge">{duplicateCount}</span>}
            {id === "doctor" && doctorCount > 0 && <span className="nav-badge">{doctorCount}</span>}
          </button>
        ))}
      </div>

      {pinned.length > 0 && (
        <div className="sidebar-section">
          <div className="sidebar-heading">{t.sidebar.favorites}</div>
          {pinned.map((p) => playlistRow(p))}
        </div>
      )}

      <div className="sidebar-section">
        <div
          className={`sidebar-heading${dropTarget === "root" ? " drop-target" : ""}`}
          {...dropProps(
            "root",
            (e) => (currentDrag(e)?.kind === "playlist" ? "move" : null),
            (e) => {
              const d = currentDrag(e);
              if (d?.kind === "playlist") run(movePlaylist(d.playlistId, null));
            },
          )}
        >
          <span>{t.sidebar.playlists}</span>
          <button
            className="icon-btn small"
            aria-label={t.sidebar.newPlaylistOrFolder}
            title={t.sidebar.new}
            onClick={(e) => setMenu({ kind: "new", x: e.clientX, y: e.clientY })}
          >
            <Plus size={16} />
          </button>
        </div>
        {tree.playlists.length > 6 && (
          <label className="sidebar-search">
            <Search size={14} />
            <input placeholder={t.sidebar.searchPlaylists} value={filter} onChange={(e) => setFilter(e.target.value)} onKeyDown={(e) => e.key === "Escape" && setFilter("")} />
            {filter && (
              <button className="icon-btn small" aria-label={t.topbar.clearSearch} onClick={() => setFilter("")}>
                <X size={12} />
              </button>
            )}
          </label>
        )}
        {f ? (
          matches.length ? matches.map((p) => playlistRow(p)) : <p className="sidebar-empty">{t.sidebar.noMatch}</p>
        ) : (
          <>
            {rootFolders.map((folder) => renderFolder(folder, 0))}
            {rootPlaylists.map((p) => playlistRow(p))}
            {tree.playlists.length === 0 && tree.folders.length === 0 && <p className="sidebar-empty">{t.sidebar.noPlaylists}</p>}
          </>
        )}
      </div>

      {footer && <div className="sidebar-footer">{footer}</div>}

      {menu && (
        <Menu x={menu.x} y={menu.y} onClose={() => setMenu(null)}>
          {menu.kind === "new" && (
            <>
              <button className="menu-item" onClick={() => { setMenu(null); setDialog({ kind: "new-playlist", folderId: null }); }}>
                <ListMusic size={14} /> {t.sidebar.newPlaylist}
              </button>
              <button className="menu-item" onClick={() => { setMenu(null); app.editSmart(); }}>
                <Sparkles size={14} /> {t.sidebar.newSmart}
              </button>
              <button className="menu-item" onClick={() => { setMenu(null); setDialog({ kind: "new-folder", parentId: null }); }}>
                <FolderPlus size={14} /> {t.sidebar.newFolder}
              </button>
              <button className="menu-item" onClick={() => { setMenu(null); importPlaylist(null); }}>
                <FileDown size={14} /> {t.sidebar.importM3u}
              </button>
            </>
          )}
          {menu.kind === "playlist" && (
            <>
              <div className="menu-heading">{menu.p.name}</div>
              {menu.p.smart && (
                <button className="menu-item" onClick={() => { setMenu(null); app.editSmart({ id: menu.p.id }); }}>
                  {t.sidebar.editRules}
                </button>
              )}
              <button className="menu-item" onClick={() => { setMenu(null); run(setPlaylistPinned(menu.p.id, !menu.p.pinned)); }}>
                {menu.p.pinned ? t.sidebar.unpin : t.sidebar.pin}
              </button>
              <button className="menu-item" onClick={() => { setMenu(null); setDialog({ kind: "rename-playlist", p: menu.p }); }}>
                {t.sidebar.rename}
              </button>
              <button className="menu-item" onClick={() => setMenu({ kind: "move", p: menu.p, x: menu.x, y: menu.y })}>
                {t.sidebar.moveToFolder}
              </button>
              <button className="menu-item" onClick={() => { setMenu(null); exportPlaylistM3u(menu.p); }}>
                {t.sidebar.exportM3u}
              </button>
              <button className="menu-item" onClick={() => { setMenu(null); exportPlaylistSerato(menu.p); }}>
                {t.sidebar.exportSerato}
              </button>
              <button className="menu-item danger" onClick={() => { setMenu(null); setDialog({ kind: "delete-playlist", p: menu.p }); }}>
                {t.sidebar.delete}
              </button>
            </>
          )}
          {menu.kind === "move" && (
            <>
              <div className="menu-heading">{t.sidebar.moveTo(menu.p.name)}</div>
              <button className="menu-item" disabled={menu.p.folderId === null} onClick={() => { setMenu(null); run(movePlaylist(menu.p.id, null)); }}>
                {t.sidebar.topLevel}
              </button>
              {tree.folders.map((fo) => (
                <button key={fo.id} className="menu-item" disabled={menu.p.folderId === fo.id} onClick={() => { setMenu(null); run(movePlaylist(menu.p.id, fo.id)); }}>
                  <Folder size={14} /> {folderPath(fo, tree.folders)}
                </button>
              ))}
              {tree.folders.length === 0 && <div className="menu-empty">{t.sidebar.noFolders}</div>}
            </>
          )}
          {menu.kind === "move-folder" && (
            <>
              <div className="menu-heading">{t.sidebar.moveTo(menu.f.name)}</div>
              <button className="menu-item" disabled={menu.f.parentId === null} onClick={() => { setMenu(null); run(moveFolder(menu.f.id, null)); }}>
                {t.sidebar.topLevel}
              </button>
              {/* Not into itself or one of its own subfolders. */}
              {tree.folders
                .filter((fo) => !isWithin(fo, menu.f.id, tree.folders))
                .map((fo) => (
                  <button key={fo.id} className="menu-item" disabled={menu.f.parentId === fo.id} onClick={() => { setMenu(null); run(moveFolder(menu.f.id, fo.id)); }}>
                    <Folder size={14} /> {folderPath(fo, tree.folders)}
                  </button>
                ))}
            </>
          )}
          {menu.kind === "folder" && (
            <>
              <div className="menu-heading">{menu.f.name}</div>
              <button className="menu-item" onClick={() => { setMenu(null); setDialog({ kind: "new-playlist", folderId: menu.f.id }); }}>
                {t.sidebar.newPlaylistHere}
              </button>
              <button className="menu-item" onClick={() => { setMenu(null); setDialog({ kind: "new-folder", parentId: menu.f.id }); }}>
                {t.sidebar.newSubfolder}
              </button>
              <button className="menu-item" onClick={() => { setMenu(null); importPlaylist(menu.f.id); }}>
                {t.sidebar.importHere}
              </button>
              <button className="menu-item" onClick={() => { setMenu(null); setDialog({ kind: "rename-folder", f: menu.f }); }}>
                {t.sidebar.rename}
              </button>
              <button className="menu-item" onClick={() => setMenu({ kind: "move-folder", f: menu.f, x: menu.x, y: menu.y })}>
                {t.sidebar.moveToFolder}
              </button>
              <button className="menu-item danger" onClick={() => { setMenu(null); setDialog({ kind: "delete-folder", f: menu.f }); }}>
                {t.sidebar.dissolveFolder}
              </button>
            </>
          )}
        </Menu>
      )}

      {dialog?.kind === "new-playlist" && (
        <NameDialog
          title={t.sidebar.newPlaylist}
          initial={t.sidebar.newPlaylist}
          confirmLabel={t.sidebar.create}
          onCancel={() => setDialog(null)}
          onConfirm={async (name) => {
            setDialog(null);
            const id = await createPlaylist(name, dialog.folderId);
            onPlaylistsChanged();
            onOpenPlaylist(id);
          }}
        />
      )}
      {dialog?.kind === "report" && (
        <ConfirmDialog title={dialog.title} onCancel={() => setDialog(null)} buttons={[{ label: t.common.ok, primary: true, onClick: () => setDialog(null) }]}>
          <p>{dialog.text}</p>
          <ul className="report-list">
            {dialog.items.map((item, i) => (
              <li key={i}>{item}</li>
            ))}
          </ul>
        </ConfirmDialog>
      )}
      {dialog?.kind === "new-folder" && (
        <NameDialog
          title={t.sidebar.newFolder}
          initial={t.sidebar.newFolder}
          confirmLabel={t.sidebar.create}
          onCancel={() => setDialog(null)}
          onConfirm={(name) => { setDialog(null); run(createFolder(name, dialog.parentId)); }}
        />
      )}
      {dialog?.kind === "rename-playlist" && (
        <NameDialog
          title={t.sidebar.renamePlaylist}
          initial={dialog.p.name}
          confirmLabel={t.sidebar.rename}
          onCancel={() => setDialog(null)}
          onConfirm={(name) => { setDialog(null); run(renamePlaylist(dialog.p.id, name)); }}
        />
      )}
      {dialog?.kind === "rename-folder" && (
        <NameDialog
          title={t.sidebar.renameFolder}
          initial={dialog.f.name}
          confirmLabel={t.sidebar.rename}
          onCancel={() => setDialog(null)}
          onConfirm={(name) => { setDialog(null); run(renameFolder(dialog.f.id, name)); }}
        />
      )}
      {dialog?.kind === "delete-playlist" && (
        <ConfirmDialog
          title={t.sidebar.deletePlaylistTitle}
          onCancel={() => setDialog(null)}
          buttons={[
            { label: t.common.cancel, onClick: () => setDialog(null) },
            { label: t.sidebar.delete, danger: true, onClick: () => { setDialog(null); run(deletePlaylist(dialog.p.id)); } },
          ]}
        >
          {dialog.p.smart
            ? t.sidebar.deleteSmartText(dialog.p.name)
            : t.sidebar.deletePlaylistText(dialog.p.name, dialog.p.trackCount)}
        </ConfirmDialog>
      )}
      {dialog?.kind === "delete-folder" && (
        <ConfirmDialog
          title={t.sidebar.dissolveTitle}
          onCancel={() => setDialog(null)}
          buttons={[
            { label: t.common.cancel, onClick: () => setDialog(null) },
            { label: t.sidebar.dissolve, danger: true, onClick: () => { setDialog(null); run(deleteFolder(dialog.f.id)); } },
          ]}
        >
          {t.sidebar.dissolveText(dialog.f.name)}
        </ConfirmDialog>
      )}
    </nav>
  );
}

/** True when `f` is the folder `id` or lies somewhere below it. */
function isWithin(f: FolderInfo, id: number, all: FolderInfo[]): boolean {
  let cur: FolderInfo | undefined = f;
  while (cur) {
    if (cur.id === id) return true;
    const parentId: number | null = cur.parentId;
    cur = parentId === null ? undefined : all.find((x) => x.id === parentId);
  }
  return false;
}

function folderPath(f: FolderInfo, all: FolderInfo[]): string {
  const parts = [f.name];
  let cur = f.parentId;
  while (cur !== null) {
    const parent = all.find((x) => x.id === cur);
    if (!parent) break;
    parts.unshift(parent.name);
    cur = parent.parentId;
  }
  return parts.join(" › ");
}
