import { useEffect, useState } from "react";
import { SearchBar } from "./components/SearchBar";
import { Sidebar } from "./components/Sidebar";
import { PlayerBar } from "./components/PlayerBar";
import { EmptyView } from "./components/EmptyView";
import { AlbumGrid } from "./components/AlbumGrid";
import { ScanIndicator } from "./components/ScanIndicator";
import { SettingsDialog } from "./components/SettingsDialog";
import { formatCount } from "./lib/library";
import { useLibrary } from "./lib/useLibrary";
import { usePlayer } from "./lib/usePlayer";
import { togglePlay } from "./lib/player";
import { LIBRARY_VIEWS, type ViewId } from "./views";

export default function App() {
  const [view, setView] = useState<ViewId>("albums");
  const [query, setQuery] = useState("");
  const [settingsOpen, setSettingsOpen] = useState(false);
  const library = useLibrary();
  const player = usePlayer();

  // Space toggles playback, unless the user is typing.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      if (e.code !== "Space" || t.closest("input, textarea, select, button, [contenteditable=true]")) return;
      e.preventDefault();
      togglePlay();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  const current = LIBRARY_VIEWS.find((v) => v.id === view)!;
  const status = library.status;

  // Real views arrive with milestone 4; until then show what the scan found.
  const hint =
    status && status.trackCount > 0
      ? `${formatCount(status.trackCount)} Titel in ${formatCount(status.albumCount)} Alben eingelesen. Die Ansicht folgt in Meilenstein 4.`
      : current.emptyHint;

  return (
    <div className="app">
      <SearchBar value={query} onChange={setQuery} onOpenSettings={() => setSettingsOpen(true)} />
      <Sidebar
        active={view}
        onSelect={setView}
        footer={<ScanIndicator scanning={status?.scanning ?? false} progress={library.progress} />}
      />
      <main className="content">
        {query.trim() ? (
          <EmptyView title="Suche" hint={`Keine Ergebnisse für „${query.trim()}“.`} icon={current.icon} />
        ) : view === "albums" && status && status.albumCount > 0 ? (
          <AlbumGrid revision={library.revision} playingAlbumId={player?.track?.albumId ?? null} />
        ) : (
          <EmptyView title={current.label} hint={hint} icon={current.icon} />
        )}
      </main>
      <PlayerBar player={player} />
      {settingsOpen && <SettingsDialog library={library} player={player} onClose={() => setSettingsOpen(false)} />}
    </div>
  );
}
