import { createContext, useContext } from "react";

/** The main content area that scrolls; virtualized lists measure against it. */
export const ScrollContext = createContext<HTMLElement | null>(null);
/** Track the next track table should scroll to once it shows it ("back to what is playing"). */
export const FocusTrackContext = createContext<{ trackId: number | null; done: () => void }>({ trackId: null, done: () => {} });

export const useScrollElement = () => useContext(ScrollContext);
