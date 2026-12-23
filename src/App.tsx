import { errorText } from "./lib/errors";
import { isRemotePath } from "./lib/navidrome";
import { t } from "./i18n";
import { ArrowLeft } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AlbumGrid } from "./components/AlbumGrid";
import { AlbumView } from "./components/AlbumView";
import { EmptyView } from "./components/EmptyView";
import { ArtistsView, ArtistView, FoldersView, GenresView, GenreView, TracksView } from "./components/LibraryViews";
import { NowPlayingDialog } from "./components/NowPlayingDialog";
import { PlayerBar } from "./components/PlayerBar";
import { PlaylistView } from "./components/PlaylistView";
import { SmartEditor } from "./components/SmartEditor";
import { TagEditor } from "./components/TagEditor";
import { LyricsDialog } from "./components/LyricsDialog";
import { CoverSearchDialog } from "./components/CoverSearchDialog";
import { DiscogsDialog } from "./components/DiscogsDialog";
import { ConfirmDialog } from "./components/Dialogs";
import { getTrack, type TrackRow } from "./lib/views";
import { emptyRules, smartCreate, smartUpdate, type SmartRules } from "./lib/smart";
import { getPlaylist } from "./lib/playlists";
import { listen } from "@tauri-apps/api/event";
import { AppContext, type AppActions } from "./lib/app";
import { usePlaylistFlows } from "./lib/usePlaylistFlows";
import { ScanIndicator } from "./components/ScanIndicator";
import { SearchBar } from "./components/SearchBar";
import { SearchView } from "./components/SearchView";
import { hasFilters, NO_FILTERS, type SearchFilters } from "./lib/search";
import { SettingsDialog } from "./components/SettingsDialog";
import { UpdateBanner } from "./components/UpdateBanner";
import { Sidebar } from "./components/Sidebar";
import { togglePlay } from "./lib/player";
import { FocusTrackContext, ScrollContext } from "./lib/scroll";
import { useLibrary } from "./lib/useLibrary";
import { usePlayer } from "./lib/usePlayer";
import { QueueContext, useQueue } from "./lib/useQueue";
import { QueuePanel } from "./components/QueuePanel";
import { StatsView } from "./components/StatsView";
import { RadioView } from "./components/RadioView";
import { DuplicatesView } from "./components/DuplicatesView";
import { countDuplicates } from "./lib/duplicates";
import { doctorCount as fetchDoctorCount } from "./lib/doctor";
import { DoctorView } from "./components/DoctorView";
import { LIBRARY_VIEWS, type ViewId } from "./views";

/** A page in the content area. Sub pages remember where they came from. */
export type Route =
  | { view: ViewId }
  | { view: "album"; albumId: number; /** Opened from a genre: its tracks are highlighted. */ genre?: string }
  | { view: "artist"; name: string }
  | { view: "genre"; name: string }
  | { view: "folder"; path: string }
  | { view: "playlist"; id: number };

/** Sidebar entry a route belongs to. */
function section(r: Route): ViewId | null {
  switch (r.view) {
    case "playlist":
      return null;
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
      return t.app.back.album;
    case "artist":
      return r.name;
    case "genre":
      return r.name;
    case "folder":
      return t.app.back.folder;
    case "playlist":
      return t.app.back.playlist;
    default:
      return LIBRARY_VIEWS.some((v) => v.id === r.view) ? t.views[r.view as ViewId].label : t.app.back.back;
  }
}

/** `initialRoute`/`initialQuery` are only set by the README screenshot demo (demo.html). */
export default function App({ initialRoute, initialQuery }: { initialRoute?: Route; initialQuery?: string } = {}) {
  /** Pages to go back to. `search` restores the search that was open when the user left it. */
  const [history, setHistory] = useState<{ route: Route; scroll: number; search?: { query: string; filters: SearchFilters } }[]>([]);
  const [route, setRoute] = useState<Route>(initialRoute ?? { view: "albums" });
  const [query, setQuery] = useState(initialQuery ?? "");
  const [filters, setFilters] = useState<SearchFilters>(NO_FILTERS);
  const searching = query.trim() !== "" || hasFilters(filters);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [nowPlayingOpen, setNowPlayingOpen] = useState(false);
  const [scrollEl, setScrollEl] = useState<HTMLElement | null>(null);
  const pendingScroll = useRef<number | null>(null);
  const [focusTrack, setFocusTrack] = useState<number | null>(null);
  const focusDone = useCallback(() => setFocusTrack(null), []);
  const focus = useMemo(() => ({ trackId: focusTrack, done: focusDone }), [focusTrack, focusDone]);
  const library = useLibrary();
  const player = usePlayer();
  const queue = useQueue(player);
  const status = library.status;
  const playlists = usePlaylistFlows();
  const [smartEdit, setSmartEdit] = useState<{ id?: number; name: string; rules: SmartRules } | null>(null);
  const [dataRevision, setDataRevision] = useState(0);
  const [tagEdit, setTagEdit] = useState<TrackRow[] | null>(null);
  const [tagFailures, setTagFailures] = useState<string[] | null>(null);
  const [lyricsFor, setLyricsFor] = useState<TrackRow[] | null>(null);
  const [coverFor, setCoverFor] = useState<TrackRow[] | null>(null);
  const [discogsFor, setDiscogsFor] = useState<TrackRow[] | null>(null);
  const [duplicateCount, setDuplicateCount] = useState(0);
  const [duplicatesRevision, setDuplicatesRevision] = useState(0);
  const [doctorCount, setDoctorCount] = useState(0);
  const [doctorRevision, setDoctorRevision] = useState(0);
  const dataChanged = () => setDataRevision((n) => n + 1);

  // The sidebar lists "Duplicates" only while there are some.
  useEffect(() => {
    countDuplicates().then(setDuplicateCount, console.error);
  }, [library.revision, duplicatesRevision]);

  // The sidebar lists the Library Doctor only while it has findings (cover-only ones aside).
  useEffect(() => {
    fetchDoctorCount().then(setDoctorCount, console.error);
  }, [library.revision, doctorRevision]);

  // Nothing playing any more: do not reopen the dialog with the next track.
  const hasTrack = !!player?.track;
  useEffect(() => {
    if (!hasTrack) setNowPlayingOpen(false);
  }, [hasTrack]);

  // Play counts change when a track counts as played.
  useEffect(() => {
    const un = listen("player://played", () => setDataRevision((n) => n + 1));
    return () => {
      un.then((f) => f());
    };
  }, []);

  // Smart playlist counts in the sidebar follow ratings and play counts.
  const refreshPlaylists = playlists.refresh;
  useEffect(() => {
    if (dataRevision === 0) return;
    const t = window.setTimeout(refreshPlaylists, 800);
    return () => clearTimeout(t);
  }, [dataRevision, refreshPlaylists]);

  const navigate = (next: Route) => {
    const search = searching ? { query, filters } : undefined;
    setHistory((h) => [...h, { route, scroll: scrollEl?.scrollTop ?? 0, search }]);
    if (searching) {
      setQuery("");
      setFilters(NO_FILTERS);
    }
    setRoute(next);
    setFocusTrack(null);
    pendingScroll.current = 0;
  };
  const goBack = () => {
    const prev = history[history.length - 1];
    if (!prev) return;
    setHistory((h) => h.slice(0, -1));
    setRoute(prev.route);
    setFocusTrack(null);
    if (prev.search) {
      setQuery(prev.search.query);
      setFilters(prev.search.filters);
    }
    pendingScroll.current = prev.scroll;
  };
  const switchSection = (v: ViewId) => {
    setHistory([]);
    setQuery("");
    setFilters(NO_FILTERS);
    setRoute({ view: v });
    setFocusTrack(null);
    pendingScroll.current = 0;
  };

  // From the player bar and its dialog: back to what is playing. No extra "back" step if the page is already open.
  const openArtistOfPlaying = (name: string) => {
    setNowPlayingOpen(false);
    if (searching || route.view !== "artist" || route.name !== name) navigate({ view: "artist", name });
  };
  const goToPlaying = async () => {
    const track = player?.track;
    if (!track) return;
    setNowPlayingOpen(false);
    if (track.live) {
      if (searching || route.view !== "radio") navigate({ view: "radio" });
      return;
    }
    // Asked fresh: new tags may have moved the track to another album since it started.
    const albumId = (await getTrack(track.id).catch(() => null))?.albumId ?? track.albumId;
    if (albumId === null) return;
    if (searching || route.view !== "album" || route.albumId !== albumId) {
      navigate({ view: "album", albumId });
      // The track table scrolls to the row itself: start at the top, so short albums keep their header in view.
      pendingScroll.current = null;
      scrollEl?.scrollTo({ top: 0 });
    }
    setFocusTrack(track.id);
  };

  // Restore the scroll position once the new page has rendered.
  useEffect(() => {
    if (pendingScroll.current === null || !scrollEl) return;
    const top = pendingScroll.current;
    pendingScroll.current = null;
    requestAnimationFrame(() => requestAnimationFrame(() => scrollEl.scrollTo({ top })));
  }, [route, scrollEl]);

  // Ctrl/Cmd+P belongs to "add to playlist" (track lists): never open the webview's print dialog.
  useEffect(() => {
    const noPrint = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "p") e.preventDefault();
    };
    window.addEventListener("keydown", noPrint, true);
    return () => window.removeEventListener("keydown", noPrint, true);
  }, []);

  // Space toggles playback, Alt+Left goes back, unless the user is typing.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      if (t.closest("input, textarea, select, [contenteditable=true]")) return;
      if (e.code === "Space" && !t.closest("button")) {
        e.preventDefault();
        togglePlay();
      } else if ((e.ctrlKey || e.metaKey) && (e.key === "f" || e.key === "k")) {
        e.preventDefault();
        document.getElementById("search-input")?.focus();
      } else if (e.altKey && e.key === "ArrowLeft") {
        e.preventDefault();
        goBack();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const current = LIBRARY_VIEWS.find((v) => v.id === (section(route) ?? "tracks"))!;
  const hasTracks = !!status && status.trackCount > 0;
  const playingTrackId = player?.track?.id ?? null;
  const playingAlbumId = player?.track?.albumId ?? null;
  const common = { revision: library.revision, playingTrackId };
  const prev = history[history.length - 1];

  const actions: AppActions = {
    openAlbum: (albumId) => navigate({ view: "album", albumId }),
    openArtist: (name) => navigate({ view: "artist", name }),
    openPlaylist: (id) => navigate({ view: "playlist", id }),
    addToPlaylist: playlists.openPicker,
    addToPlaylistDirect: playlists.addDirect,
    toast: playlists.toast,
    refreshPlaylists: playlists.refresh,
    editSmart: async (init) => {
      if (init?.id !== undefined && !init.rules) {
        const p = await getPlaylist(init.id);
        if (p?.rules) setSmartEdit({ id: p.id, name: p.name, rules: p.rules });
        return;
      }
      setSmartEdit({ id: init?.id, name: init?.name ?? t.sidebar.newSmart, rules: init?.rules ?? emptyRules() });
    },
    dataChanged,
    // Navidrome songs are no files here: nothing to write tags or lyrics into.
    editTags: (tracks) => (tracks.some((r) => isRemotePath(r.path)) ? playlists.toast(errorText("err:navidrome.read_only")) : tracks.length && setTagEdit(tracks)),
    findLyrics: (tracks) => (tracks.some((r) => isRemotePath(r.path)) ? playlists.toast(errorText("err:navidrome.read_only")) : tracks.length && setLyricsFor(tracks)),
    findCover: (tracks) => (tracks.some((r) => isRemotePath(r.path)) ? playlists.toast(errorText("err:navidrome.read_only")) : tracks.length && setCoverFor(tracks)),
    findDiscogs: (tracks) => (tracks.some((r) => isRemotePath(r.path)) ? playlists.toast(errorText("err:navidrome.read_only")) : tracks.length && setDiscogsFor(tracks)),
  };

  const saveSmart = async (name: string, rules: SmartRules) => {
    const edit = smartEdit;
    setSmartEdit(null);
    if (!edit) return;
    if (edit.id !== undefined) {
      await smartUpdate(edit.id, name, rules);
      await playlists.refresh();
      playlists.toast(t.app.smartSaved);
    } else {
      const id = await smartCreate(name, rules);
      await playlists.refresh();
      navigate({ view: "playlist", id });
    }
  };

  let page;
  if (searching && hasTracks) {
    page = (
      <SearchView
        query={query}
        filters={filters}
        onFilters={setFilters}
        revision={library.revision}
        playingTrackId={playingTrackId}
        playingAlbumId={playingAlbumId}
        onOpenAlbum={(albumId) => navigate({ view: "album", albumId })}
        onOpenArtist={(name) => navigate({ view: "artist", name })}
      />
    );
  } else if (route.view === "radio") {
    page = <RadioView player={player} />;
  } else if (!hasTracks) {
    page = <EmptyView title={t.views[current.id].label} hint={t.views[current.id].empty} icon={current.icon} />;
  } else {
    switch (route.view) {
      case "albums":
        page = <AlbumGrid revision={library.revision} playingAlbumId={playingAlbumId} onOpen={(albumId) => navigate({ view: "album", albumId })} />;
        break;
      case "album":
        page = <AlbumView key={route.albumId} albumId={route.albumId} genre={route.genre} playingTrackId={playingTrackId} revision={library.revision} checkingQuality={library.quality.running} />;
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
        page = (
          <GenreView
            key={route.name}
            name={route.name}
            {...common}
            playingAlbumId={playingAlbumId}
            onOpenAlbum={(albumId) => navigate({ view: "album", albumId, genre: route.name })}
          />
        );
        break;
      case "duplicates":
        page = <DuplicatesView revision={library.revision} onChanged={() => { setDuplicatesRevision((r) => r + 1); dataChanged(); }} />;
        break;
      case "doctor":
        page = <DoctorView revision={library.revision} onChanged={() => setDoctorRevision((r) => r + 1)} />;
        break;
      case "stats":
        page = <StatsView revision={library.revision + dataRevision} />;
        break;
      case "playlist":
        page = (
          <PlaylistView
            key={route.id}
            playlistId={route.id}
            playingTrackId={playingTrackId}
            revision={library.revision}
            playlistsRevision={playlists.revision}
            dataRevision={dataRevision}
            onChanged={playlists.refresh}
          />
        );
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
    <AppContext.Provider value={actions}>
    <QueueContext.Provider value={queue}>
    <div className="app">
      <SearchBar value={query} onChange={setQuery} onOpenSettings={() => setSettingsOpen(true)} />
      <Sidebar
        active={section(route)}
        onSelect={switchSection}
        tree={playlists.tree}
        activePlaylistId={route.view === "playlist" ? route.id : null}
        onOpenPlaylist={(id) => (route.view === "playlist" ? setRoute({ view: "playlist", id }) : navigate({ view: "playlist", id }))}
        onPlaylistsChanged={playlists.refresh}
        duplicateCount={duplicateCount}
        doctorCount={doctorCount}
        footer={
          <ScanIndicator
            scanning={status?.scanning ?? false}
            progress={library.progress}
            analysing={library.analysis.running}
            analysis={library.analysis.progress}
            checking={library.quality.running}
            check={library.quality.progress}
            measuring={library.loudness.running}
            measure={library.loudness.progress}
          />
        }
      />
      <main className="content" ref={setScrollEl}>
        <ScrollContext.Provider value={scrollEl}>
        <FocusTrackContext.Provider value={focus}>
          {prev && !searching && hasTracks && (
            <button className="back-link floating" onClick={goBack} title={t.app.backHint}>
              <ArrowLeft size={16} /> {backLabel(prev.route)}
            </button>
          )}
          {page}
          {!hasTracks && status && status.folders.length > 0 && status.scanning && (
            <p className="muted center">{t.app.readSoFar(status.trackCount)}</p>
          )}
        </FocusTrackContext.Provider>
        </ScrollContext.Provider>
      </main>
      {queue.open && <QueuePanel queue={queue} />}
      <PlayerBar
        player={player}
        queueOpen={queue.open}
        onToggleQueue={() => queue.setOpen(!queue.open)}
        infoOpen={nowPlayingOpen}
        onToggleInfo={() => setNowPlayingOpen((open) => !open)}
        onGoToPlaying={goToPlaying}
        onOpenArtist={openArtistOfPlaying}
      />
      {nowPlayingOpen && player?.track && (
        <NowPlayingDialog
          track={player.track}
          revision={library.revision + dataRevision}
          onClose={() => setNowPlayingOpen(false)}
          onGoToPlaying={goToPlaying}
          onOpenArtist={openArtistOfPlaying}
        />
      )}
      {settingsOpen && <SettingsDialog library={library} player={player} onClose={() => setSettingsOpen(false)} />}
      <UpdateBanner />
      {playlists.ui}
      {tagEdit && (
        <TagEditor
          tracks={tagEdit}
          onCancel={() => setTagEdit(null)}
          onDone={(r) => {
            setTagEdit(null);
            if (r.failed.length) setTagFailures(r.failed.map(errorText));
            if (r.written) playlists.toast(t.app.tagsSaved(r.written));
          }}
        />
      )}
      {lyricsFor && (
        <LyricsDialog
          tracks={lyricsFor}
          onCancel={() => setLyricsFor(null)}
          onDone={(r) => {
            setLyricsFor(null);
            if (r.failed.length) setTagFailures(r.failed.map(errorText));
            if (r.written) playlists.toast(t.app.lyricsSaved(r.written));
          }}
        />
      )}
      {coverFor && (
        <CoverSearchDialog
          tracks={coverFor}
          onCancel={() => setCoverFor(null)}
          onDone={(r) => {
            setCoverFor(null);
            if (r.failed.length) setTagFailures(r.failed.map(errorText));
            if (r.written) playlists.toast(t.app.coverSaved(r.written));
          }}
        />
      )}
      {discogsFor && (
        <DiscogsDialog
          tracks={discogsFor}
          onCancel={() => setDiscogsFor(null)}
          onDone={(r) => {
            setDiscogsFor(null);
            if (r.failed.length) setTagFailures(r.failed.map(errorText));
            if (r.written) playlists.toast(t.app.tagsSaved(r.written));
          }}
        />
      )}
      {tagFailures && (
        <ConfirmDialog title={t.app.notAllSaved} onCancel={() => setTagFailures(null)} buttons={[{ label: t.common.ok, primary: true, onClick: () => setTagFailures(null) }]}>
          <p>{t.app.notAllSavedText}</p>
          <ul className="failed-list">
            {tagFailures.map((f) => (
              <li key={f}>{f}</li>
            ))}
          </ul>
        </ConfirmDialog>
      )}
      {smartEdit && (
        <SmartEditor
          title={smartEdit.id !== undefined ? t.app.editSmart : t.sidebar.newSmart}
          initialName={smartEdit.name}
          initialRules={smartEdit.rules}
          onSave={saveSmart}
          onCancel={() => setSmartEdit(null)}
        />
      )}
    </div>
    </QueueContext.Provider>
    </AppContext.Provider>
  );
}
