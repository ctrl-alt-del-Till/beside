import { t } from "../i18n";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { ConfirmDialog, Toast } from "../components/Dialogs";
import { PlaylistPicker, type MemberChange } from "../components/PlaylistPicker";
import {
  addToPlaylist,
  countPresent,
  createPlaylist,
  playlistMembership,
  playlistTree,
  removeTracksFromPlaylist,
  type PlaylistTree,
} from "./playlists";

const TOAST_MS = 2600;


/**
 * Everything around adding tracks to playlists: the picker, the duplicate question and the
 * confirmation toast. Returns the playlist tree, actions and the UI to render.
 */
export function usePlaylistFlows() {
  const [tree, setTree] = useState<PlaylistTree>({ folders: [], playlists: [] });
  const [picker, setPicker] = useState<{ trackIds: number[]; membership: Map<number, number> } | null>(null);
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

  const nameOf = useCallback((id: number) => tree.playlists.find((p) => p.id === id)?.name ?? t.playlist.eyebrow, [tree]);

  const finishAdd = useCallback(
    async (playlistId: number, trackIds: number[], skipDuplicates: boolean, name?: string) => {
      const r = await addToPlaylist(playlistId, trackIds, skipDuplicates);
      await refresh();
      const target = name ?? nameOf(playlistId);
      if (r.added === 0) toast(t.flows.nothingAdded(target));
      else toast(t.flows.added(r.added, target, r.skipped));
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
    if (!trackIds.length) return;
    playlistMembership(trackIds).then(
      (membership) => setPicker({ trackIds, membership }),
      (e) => {
        console.error(e);
        setPicker({ trackIds, membership: new Map() });
      },
    );
  }, []);

  /** Saves the picker's check marks: adds missing tracks (no duplicates) or removes them. */
  const applyChanges = useCallback(
    async (trackIds: number[], changes: Map<number, MemberChange>) => {
      let added = 0;
      let removed = 0;
      for (const [id, change] of changes) {
        if (change === "add") added += (await addToPlaylist(id, trackIds, true)).added;
        else removed += await removeTracksFromPlaylist(id, trackIds);
      }
      await refresh();
      toast(t.flows.applied(added, removed, changes.size));
    },
    [refresh, toast],
  );

  let ui: ReactNode = null;
  if (picker) {
    const { trackIds, membership } = picker;
    ui = (
      <PlaylistPicker
        playlists={tree.playlists.filter((p) => !p.smart)}
        count={new Set(trackIds).size}
        membership={membership}
        onClose={() => setPicker(null)}
        onPick={(id) => {
          setPicker(null);
          addDirect(id, trackIds);
        }}
        onApply={(changes) => {
          setPicker(null);
          applyChanges(trackIds, changes).catch(console.error);
        }}
        onCreate={async (name) => {
          setPicker(null);
          const finalName = name || t.sidebar.newPlaylist;
          const id = await createPlaylist(finalName);
          await finishAdd(id, trackIds, false, finalName);
        }}
      />
    );
  } else if (duplicates) {
    const { playlistId, trackIds, present } = duplicates;
    const all = present >= trackIds.length;
    const close = () => setDuplicates(null);
    ui = (
      <ConfirmDialog
        title={t.flows.duplicatesTitle}
        onCancel={close}
        buttons={[
          { label: t.common.cancel, onClick: close },
          { label: t.flows.addAnyway, onClick: () => { close(); finishAdd(playlistId, trackIds, false); } },
          ...(all ? [] : [{ label: t.flows.skip, primary: true, onClick: () => { close(); finishAdd(playlistId, trackIds, true); } }]),
        ]}
      >
        {all
          ? t.flows.allPresent(trackIds.length, nameOf(playlistId))
          : t.flows.somePresent(present, trackIds.length, nameOf(playlistId))}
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
