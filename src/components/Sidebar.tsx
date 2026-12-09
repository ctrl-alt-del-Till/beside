import { locale } from "../i18n";
import { ChevronDown, ChevronRight, Folder, FolderPlus, ListMusic, Pin, Plus, Search, Sparkles, X } from "lucide-react";
import { useMemo, useState, type ReactNode } from "react";
import {
  createFolder,
  createPlaylist,
  deleteFolder,
  deletePlaylist,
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

interface Props {
  active: ViewId | null;
  onSelect: (view: ViewId) => void;
  tree: PlaylistTree;
  activePlaylistId: number | null;
  onOpenPlaylist: (id: number) => void;
  onPlaylistsChanged: () => void;
  footer?: ReactNode;
}

type MenuState =
  | { kind: "playlist"; p: PlaylistInfo; x: number; y: number }
  | { kind: "folder"; f: FolderInfo; x: number; y: number }
  | { kind: "move"; p: PlaylistInfo; x: number; y: number }
  | { kind: "new"; x: number; y: number };

type DialogState =
  | { kind: "new-playlist"; folderId: number | null }
  | { kind: "new-folder"; parentId: number | null }
  | { kind: "rename-playlist"; p: PlaylistInfo }
  | { kind: "rename-folder"; f: FolderInfo }
  | { kind: "delete-playlist"; p: PlaylistInfo }
  | { kind: "delete-folder"; f: FolderInfo };

export function Sidebar({ active, onSelect, tree, activePlaylistId, onOpenPlaylist, onPlaylistsChanged, footer }: Props) {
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
      title={`${p.name} · ${p.trackCount} Titel`}
    >
      {p.smart ? <Sparkles size={16} /> : <ListMusic size={16} />}
      <span className="nav-label">{p.name}</span>
      <span className="count-badge" aria-label={`${p.trackCount} Titel`}>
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
              <div className="sidebar-empty" style={{ paddingLeft: 28 + depth * 16 }}>Leer</div>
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
        <div className="sidebar-heading">Bibliothek</div>
        {LIBRARY_VIEWS.map(({ id, label, icon: Icon }) => (
          <button key={id} className={`nav-item${active === id ? " active" : ""}`} onClick={() => onSelect(id)}>
            <Icon size={18} />
            <span>{label}</span>
          </button>
        ))}
      </div>

      {pinned.length > 0 && (
        <div className="sidebar-section">
          <div className="sidebar-heading">Favoriten</div>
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
          <span>Playlists</span>
          <button
            className="icon-btn small"
            aria-label="Neue Playlist oder Ordner"
            title="Neu"
            onClick={(e) => setMenu({ kind: "new", x: e.clientX, y: e.clientY })}
          >
            <Plus size={16} />
          </button>
        </div>
        {tree.playlists.length > 6 && (
          <label className="sidebar-search">
            <Search size={14} />
            <input placeholder="Playlists suchen" value={filter} onChange={(e) => setFilter(e.target.value)} onKeyDown={(e) => e.key === "Escape" && setFilter("")} />
            {filter && (
              <button className="icon-btn small" aria-label="Suche leeren" onClick={() => setFilter("")}>
                <X size={12} />
              </button>
            )}
          </label>
        )}
        {f ? (
          matches.length ? matches.map((p) => playlistRow(p)) : <p className="sidebar-empty">Keine Playlist gefunden.</p>
        ) : (
          <>
            {rootFolders.map((folder) => renderFolder(folder, 0))}
            {rootPlaylists.map((p) => playlistRow(p))}
            {tree.playlists.length === 0 && tree.folders.length === 0 && <p className="sidebar-empty">Noch keine Playlists.</p>}
          </>
        )}
      </div>

      {footer && <div className="sidebar-footer">{footer}</div>}

      {menu && (
        <Menu x={menu.x} y={menu.y} onClose={() => setMenu(null)}>
          {menu.kind === "new" && (
            <>
              <button className="menu-item" onClick={() => { setMenu(null); setDialog({ kind: "new-playlist", folderId: null }); }}>
                <ListMusic size={14} /> Neue Playlist
              </button>
              <button className="menu-item" onClick={() => { setMenu(null); app.editSmart(); }}>
                <Sparkles size={14} /> Neue Smart-Playlist
              </button>
              <button className="menu-item" onClick={() => { setMenu(null); setDialog({ kind: "new-folder", parentId: null }); }}>
                <FolderPlus size={14} /> Neuer Ordner
              </button>
            </>
          )}
          {menu.kind === "playlist" && (
            <>
              <div className="menu-heading">{menu.p.name}</div>
              {menu.p.smart && (
                <button className="menu-item" onClick={() => { setMenu(null); app.editSmart({ id: menu.p.id }); }}>
                  Regeln bearbeiten …
                </button>
              )}
              <button className="menu-item" onClick={() => { setMenu(null); run(setPlaylistPinned(menu.p.id, !menu.p.pinned)); }}>
                {menu.p.pinned ? "Von Favoriten lösen" : "An Favoriten anheften"}
              </button>
              <button className="menu-item" onClick={() => { setMenu(null); setDialog({ kind: "rename-playlist", p: menu.p }); }}>
                Umbenennen
              </button>
              <button className="menu-item" onClick={() => setMenu({ kind: "move", p: menu.p, x: menu.x, y: menu.y })}>
                In Ordner verschieben …
              </button>
              <button className="menu-item danger" onClick={() => { setMenu(null); setDialog({ kind: "delete-playlist", p: menu.p }); }}>
                Löschen
              </button>
            </>
          )}
          {menu.kind === "move" && (
            <>
              <div className="menu-heading">„{menu.p.name}“ verschieben nach</div>
              <button className="menu-item" disabled={menu.p.folderId === null} onClick={() => { setMenu(null); run(movePlaylist(menu.p.id, null)); }}>
                Oberste Ebene
              </button>
              {tree.folders.map((fo) => (
                <button key={fo.id} className="menu-item" disabled={menu.p.folderId === fo.id} onClick={() => { setMenu(null); run(movePlaylist(menu.p.id, fo.id)); }}>
                  <Folder size={14} /> {folderPath(fo, tree.folders)}
                </button>
              ))}
              {tree.folders.length === 0 && <div className="menu-empty">Noch keine Ordner. Lege einen über „+“ an.</div>}
            </>
          )}
          {menu.kind === "folder" && (
            <>
              <div className="menu-heading">{menu.f.name}</div>
              <button className="menu-item" onClick={() => { setMenu(null); setDialog({ kind: "new-playlist", folderId: menu.f.id }); }}>
                Neue Playlist hier
              </button>
              <button className="menu-item" onClick={() => { setMenu(null); setDialog({ kind: "new-folder", parentId: menu.f.id }); }}>
                Neuer Unterordner
              </button>
              <button className="menu-item" onClick={() => { setMenu(null); setDialog({ kind: "rename-folder", f: menu.f }); }}>
                Umbenennen
              </button>
              <button className="menu-item danger" onClick={() => { setMenu(null); setDialog({ kind: "delete-folder", f: menu.f }); }}>
                Ordner auflösen
              </button>
            </>
          )}
        </Menu>
      )}

      {dialog?.kind === "new-playlist" && (
        <NameDialog
          title="Neue Playlist"
          initial="Neue Playlist"
          confirmLabel="Anlegen"
          onCancel={() => setDialog(null)}
          onConfirm={async (name) => {
            setDialog(null);
            const id = await createPlaylist(name, dialog.folderId);
            onPlaylistsChanged();
            onOpenPlaylist(id);
          }}
        />
      )}
      {dialog?.kind === "new-folder" && (
        <NameDialog
          title="Neuer Ordner"
          initial="Neuer Ordner"
          confirmLabel="Anlegen"
          onCancel={() => setDialog(null)}
          onConfirm={(name) => { setDialog(null); run(createFolder(name, dialog.parentId)); }}
        />
      )}
      {dialog?.kind === "rename-playlist" && (
        <NameDialog
          title="Playlist umbenennen"
          initial={dialog.p.name}
          confirmLabel="Umbenennen"
          onCancel={() => setDialog(null)}
          onConfirm={(name) => { setDialog(null); run(renamePlaylist(dialog.p.id, name)); }}
        />
      )}
      {dialog?.kind === "rename-folder" && (
        <NameDialog
          title="Ordner umbenennen"
          initial={dialog.f.name}
          confirmLabel="Umbenennen"
          onCancel={() => setDialog(null)}
          onConfirm={(name) => { setDialog(null); run(renameFolder(dialog.f.id, name)); }}
        />
      )}
      {dialog?.kind === "delete-playlist" && (
        <ConfirmDialog
          title="Playlist löschen?"
          onCancel={() => setDialog(null)}
          buttons={[
            { label: "Abbrechen", onClick: () => setDialog(null) },
            { label: "Löschen", danger: true, onClick: () => { setDialog(null); run(deletePlaylist(dialog.p.id)); } },
          ]}
        >
          {dialog.p.smart
            ? `Die Smart-Playlist „${dialog.p.name}“ wird gelöscht. Die Titel bleiben in der Bibliothek.`
            : `„${dialog.p.name}“ mit ${dialog.p.trackCount} Titeln wird gelöscht. Die Musikdateien bleiben erhalten.`}
        </ConfirmDialog>
      )}
      {dialog?.kind === "delete-folder" && (
        <ConfirmDialog
          title="Ordner auflösen?"
          onCancel={() => setDialog(null)}
          buttons={[
            { label: "Abbrechen", onClick: () => setDialog(null) },
            { label: "Auflösen", danger: true, onClick: () => { setDialog(null); run(deleteFolder(dialog.f.id)); } },
          ]}
        >
          Der Ordner „{dialog.f.name}“ wird entfernt. Die Playlists darin bleiben erhalten und rutschen eine Ebene nach oben.
        </ConfirmDialog>
      )}
    </nav>
  );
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
