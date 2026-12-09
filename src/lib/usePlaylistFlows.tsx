import { locale } from "../i18n";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { ConfirmDialog, Toast } from "../components/Dialogs";
import { PlaylistPicker } from "../components/PlaylistPicker";
import { addToPlaylist, countPresent, createPlaylist, playlistTree, type PlaylistTree } from "./playlists";

const TOAST_MS = 2600;

function titles(n: number) {
  return n === 1 ? "1 Titel" : `${n.toLocaleString(locale)} Titel`;
}

/**
 * Everything around adding tracks to playlists: the picker, the duplicate question and the
 * confirmation toast. Returns the playlist tree, actions and the UI to render.
 */
export function usePlaylistFlows() {
  const [tree, setTree] = useState<PlaylistTree>({ folders: [], playlists: [] });
  const [picker, setPicker] = useState<number[] | null>(null);
  const [duplicates, setDuplicates] = useState<{ playlistId: number; trackIds: number[]; present: number } | null>(null);
  const [toastMsg, setToastMsg] = useState<string | null>(null);
  const toastTimer = useRef<number>(undefined);

  /** Increments whenever playlists changed, so open playlist views reload. */
  const [revision, setRevision] = useState(0);
  const refresh = useCallback(
    () =>
      playlistTree().then((t) => {
        setTree(t);
        setRevision((r) => r + 1);
      }, console.error),
    [],
  );
  useEffect(() => {
    refresh();
  }, [refresh]);

  const toast = useCallback((message: string) => {
    setToastMsg(message);
    clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToastMsg(null), TOAST_MS);
  }, []);

  const nameOf = useCallback((id: number) => tree.playlists.find((p) => p.id === id)?.name ?? "Playlist", [tree]);

  const finishAdd = useCallback(
    async (playlistId: number, trackIds: number[], skipDuplicates: boolean, name?: string) => {
      const r = await addToPlaylist(playlistId, trackIds, skipDuplicates);
      await refresh();
      const target = `„${name ?? nameOf(playlistId)}“`;
      if (r.added === 0) toast(`Nichts hinzugefügt, alles ist schon in ${target}.`);
      else toast(`${titles(r.added)} zu ${target} hinzugefügt${r.skipped ? `, ${r.skipped} übersprungen` : ""}.`);
    },
    [refresh, toast, nameOf],
  );

  /** Adds, but asks first if some tracks are already in the playlist. */
  const addDirect = useCallback(
    async (playlistId: number, trackIds: number[]) => {
      if (!trackIds.length) return;
      const present = await countPresent(playlistId, trackIds);
      if (present > 0) setDuplicates({ playlistId, trackIds, present });
      else await finishAdd(playlistId, trackIds, false);
    },
    [finishAdd],
  );

  const openPicker = useCallback((trackIds: number[]) => {
    if (trackIds.length) setPicker(trackIds);
  }, []);

  let ui: ReactNode = null;
  if (picker) {
    ui = (
      <PlaylistPicker
        playlists={tree.playlists.filter((p) => !p.smart)}
        count={picker.length}
        onClose={() => setPicker(null)}
        onPick={(id) => {
          setPicker(null);
          addDirect(id, picker);
        }}
        onCreate={async (name) => {
          setPicker(null);
          const finalName = name || "Neue Playlist";
          const id = await createPlaylist(finalName);
          await finishAdd(id, picker, false, finalName);
        }}
      />
    );
  } else if (duplicates) {
    const { playlistId, trackIds, present } = duplicates;
    const all = present >= trackIds.length;
    const close = () => setDuplicates(null);
    ui = (
      <ConfirmDialog
        title="Schon in der Playlist"
        onCancel={close}
        buttons={[
          { label: "Abbrechen", onClick: close },
          { label: "Trotzdem hinzufügen", onClick: () => { close(); finishAdd(playlistId, trackIds, false); } },
          ...(all ? [] : [{ label: "Überspringen", primary: true, onClick: () => { close(); finishAdd(playlistId, trackIds, true); } }]),
        ]}
      >
        {all
          ? `${trackIds.length === 1 ? "Dieser Titel ist" : `Alle ${trackIds.length} Titel sind`} schon in „${nameOf(playlistId)}“.`
          : `${present} von ${trackIds.length} Titeln sind schon in „${nameOf(playlistId)}“. Die doppelten überspringen oder trotzdem hinzufügen?`}
      </ConfirmDialog>
    );
  }

  return {
    tree,
    revision,
    refresh,
    openPicker,
    addDirect,
    toast,
    ui: (
      <>
        {ui}
        {toastMsg && <Toast message={toastMsg} />}
      </>
    ),
  };
}
