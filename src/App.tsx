import { ArrowLeft } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { AlbumGrid } from "./components/AlbumGrid";
import { AlbumView } from "./components/AlbumView";
import { EmptyView } from "./components/EmptyView";
import { ArtistsView, ArtistView, FoldersView, GenresView, GenreView, TracksView } from "./components/LibraryViews";
import { PlayerBar } from "./components/PlayerBar";
import { ScanIndicator } from "./components/ScanIndicator";
import { SearchBar } from "./components/SearchBar";
import { SettingsDialog } from "./components/SettingsDialog";
import { Sidebar } from "./components/Sidebar";
import { formatCount } from "./lib/library";
import { togglePlay } from "./lib/player";
import { ScrollContext } from "./lib/scroll";
import { useLibrary } from "./lib/useLibrary";
import { usePlayer } from "./lib/usePlayer";
import { LIBRARY_VIEWS, type ViewId } from "./views";

/** A page in the content area. Sub pages remember where they came from. */
type Route =
  | { view: ViewId }
  | { view: "album"; albumId: number }
  | { view: "artist"; name: string }
  | { view: "genre"; name: string }
  | { view: "folder"; path: string };

/** Sidebar entry a route belongs to. */
function section(r: Route): ViewId {
  switch (r.view) {
    case "album":
      return "albums";
    case "artist":
      return "artists";
    case "genre":
      return "genres";
    case "folder":
      return "folders";
    default:
      return r.view;
  }
}

function backLabel(r: Route): string {
  switch (r.view) {
    case "album":
      return "Album";
    case "artist":
      return r.name;
    case "genre":
      return r.name;
    case "folder":
      return "Ordner";
    default:
      return LIBRARY_VIEWS.find((v) => v.id === r.view)?.label ?? "Zurück";
  }
}

export default function App() {
  const [history, setHistory] = useState<{ route: Route; scroll: number }[]>([]);
  const [route, setRoute] = useState<Route>({ view: "albums" });
  const [query, setQuery] = useState("");
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [scrollEl, setScrollEl] = useState<HTMLElement | null>(null);
  const pendingScroll = useRef<number | null>(null);
  const library = useLibrary();
  const player = usePlayer();
  const status = library.status;

  const navigate = (next: Route) => {
    setHistory((h) => [...h, { route, scroll: scrollEl?.scrollTop ?? 0 }]);
    setRoute(next);
    pendingScroll.current = 0;
  };
  const goBack = () => {
    const prev = history[history.length - 1];
    if (!prev) return;
    setHistory((h) => h.slice(0, -1));
    setRoute(prev.route);
    pendingScroll.current = prev.scroll;
  };
  const switchSection = (v: ViewId) => {
    setHistory([]);
    setRoute({ view: v });
    pendingScroll.current = 0;
  };

  // Restore the scroll position once the new page has rendered.
  useEffect(() => {
    if (pendingScroll.current === null || !scrollEl) return;
    const top = pendingScroll.current;
    pendingScroll.current = null;
    requestAnimationFrame(() => requestAnimationFrame(() => scrollEl.scrollTo({ top })));
  }, [route, scrollEl]);

  // Space toggles playback, Alt+Left goes back, unless the user is typing.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      if (t.closest("input, textarea, select, [contenteditable=true]")) return;
      if (e.code === "Space" && !t.closest("button")) {
        e.preventDefault();
        togglePlay();
      } else if (e.altKey && e.key === "ArrowLeft") {
        e.preventDefault();
        goBack();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const current = LIBRARY_VIEWS.find((v) => v.id === section(route))!;
  const hasTracks = !!status && status.trackCount > 0;
  const playingTrackId = player?.track?.id ?? null;
  const playingAlbumId = player?.track?.albumId ?? null;
  const common = { revision: library.revision, playingTrackId };
  const prev = history[history.length - 1];

  let page;
  if (query.trim()) {
    page = <EmptyView title="Suche" hint={`Die Suche folgt in Meilenstein 5. Gesucht: „${query.trim()}“.`} icon={current.icon} />;
  } else if (!hasTracks) {
    page = <EmptyView title={current.label} hint={current.emptyHint} icon={current.icon} />;
  } else {
    switch (route.view) {
      case "albums":
        page = <AlbumGrid revision={library.revision} playingAlbumId={playingAlbumId} onOpen={(albumId) => navigate({ view: "album", albumId })} />;
        break;
      case "album":
        page = <AlbumView key={route.albumId} albumId={route.albumId} playingTrackId={playingTrackId} revision={library.revision} />;
        break;
      case "artists":
        page = <ArtistsView revision={library.revision} onOpen={(name) => navigate({ view: "artist", name })} />;
        break;
      case "artist":
        page = (
          <ArtistView
            key={route.name}
            name={route.name}
            {...common}
            playingAlbumId={playingAlbumId}
            onOpenAlbum={(albumId) => navigate({ view: "album", albumId })}
          />
        );
        break;
      case "tracks":
        page = <TracksView {...common} />;
        break;
      case "genres":
        page = <GenresView revision={library.revision} onOpen={(name) => navigate({ view: "genre", name })} />;
        break;
      case "genre":
        page = <GenreView key={route.name} name={route.name} {...common} />;
        break;
      case "folders":
      case "folder":
        page = (
          <FoldersView
            path={route.view === "folder" ? route.path : null}
            {...common}
            onOpen={(path) => (path === null ? switchSection("folders") : navigate({ view: "folder", path }))}
          />
        );
        break;
    }
  }

  return (
    <div className="app">
      <SearchBar value={query} onChange={setQuery} onOpenSettings={() => setSettingsOpen(true)} />
      <Sidebar
        active={section(route)}
        onSelect={switchSection}
        footer={<ScanIndicator scanning={status?.scanning ?? false} progress={library.progress} />}
      />
      <main className="content" ref={setScrollEl}>
        <ScrollContext.Provider value={scrollEl}>
          {prev && !query.trim() && hasTracks && (
            <button className="back-link floating" onClick={goBack} title="Zurück (Alt+←)">
              <ArrowLeft size={16} /> {backLabel(prev.route)}
            </button>
          )}
          {page}
          {!hasTracks && status && status.folders.length > 0 && status.scanning && (
            <p className="muted center">{formatCount(status.trackCount)} Titel bisher eingelesen …</p>
          )}
        </ScrollContext.Provider>
      </main>
      <PlayerBar player={player} />
      {settingsOpen && <SettingsDialog library={library} player={player} onClose={() => setSettingsOpen(false)} />}
    </div>
  );
}
