import { Search, Settings, X } from "lucide-react";

interface Props {
  value: string;
  onChange: (value: string) => void;
  onOpenSettings: () => void;
}

export function SearchBar({ value, onChange, onOpenSettings }: Props) {
  return (
    <header className="topbar">
      <div className="brand">Musikplayer</div>
      <label className="search">
        <Search size={16} className="search-icon" />
        <input
          id="search-input"
          type="search"
          placeholder="Künstler, Alben, Titel, Genres, Kommentare …  (Strg+F)"
          value={value}
          onChange={(e) => onChange(e.target.value)}
          onKeyDown={(e) => e.key === "Escape" && onChange("")}
          spellCheck={false}
        />
        {value && (
          <button className="icon-btn search-clear" onClick={() => onChange("")} aria-label="Suche leeren">
            <X size={14} />
          </button>
        )}
      </label>
      <button className="icon-btn" aria-label="Einstellungen" title="Einstellungen" onClick={onOpenSettings}>
        <Settings size={18} />
      </button>
    </header>
  );
}
