import { createContext, useContext } from "react";

/** The main content area that scrolls; virtualized lists measure against it. */
export const ScrollContext = createContext<HTMLElement | null>(null);
export const useScrollElement = () => useContext(ScrollContext);
