import { useEffect, useState } from "react";
import { onPlayerPosition, onPlayerState, playerState, type PlayerState } from "./player";

export function usePlayer(): PlayerState | null {
  const [state, setState] = useState<PlayerState | null>(null);

  useEffect(() => {
    playerState().then(setState, console.error);
    const unlisten = [
      onPlayerState(setState),
      onPlayerPosition((positionMs) => setState((s) => (s ? { ...s, positionMs } : s))),
    ];
    return () => unlisten.forEach((p) => p.then((f) => f()));
  }, []);

  return state;
}
