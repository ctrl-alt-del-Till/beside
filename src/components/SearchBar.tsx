import { Search, Settings, X } from "lucide-react";
import { t } from "../i18n";
import { Logo } from "./Logo";

interface Props {
  value: string;
  onChange: (value: string) => void;
  onOpenSettings: () => void;
}

export function SearchBar({ value, onChange, onOpenSettings }: Props) {
  return (
    <header className="topbar">
      <div className="brand">
        <Logo size={26} />
        <span>{t.app.name}</span>
      </div>
      <label className="search">
        <Search size={16} className="search-icon" />
        <input
          id="search-input"
          type="search"
          placeholder={t.topbar.searchPlaceholder}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          onKeyDown={(e) => e.key === "Escape" && onChange("")}
          spellCheck={false}
        />
        {value && (
          <button className="icon-btn search-clear" onClick={() => onChange("")} aria-label={t.topbar.clearSearch}>
            <X size={14} />
          </button>
        )}
      </label>
      <button className="icon-btn" aria-label={t.topbar.settings} title={t.topbar.settings} onClick={onOpenSettings}>
        <Settings size={18} />
      </button>
    </header>
  );
}
