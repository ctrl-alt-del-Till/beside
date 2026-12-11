import React from "react";
import ReactDOM from "react-dom/client";
import "@fontsource-variable/inter";
import "./styles.css";
import App from "./App";
import { MiniPlayer } from "./components/MiniPlayer";
import { isMiniWindow } from "./lib/mini";
import { applyTheme, loadTheme } from "./lib/theme";

// Before the first render, so the app never flashes in the wrong color.
applyTheme(loadTheme());

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {isMiniWindow() ? <MiniPlayer /> : <App />}
  </React.StrictMode>,
);
