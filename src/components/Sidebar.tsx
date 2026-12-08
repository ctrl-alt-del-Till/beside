import { Plus } from "lucide-react";
import type { ReactNode } from "react";
import { LIBRARY_VIEWS, type ViewId } from "../views";

interface Props {
  active: ViewId;
  onSelect: (view: ViewId) => void;
  footer?: ReactNode;
}

export function Sidebar({ active, onSelect, footer }: Props) {
  return (
    <nav className="sidebar">
      <div className="sidebar-section">
        <div className="sidebar-heading">Bibliothek</div>
        {LIBRARY_VIEWS.map(({ id, label, icon: Icon }) => (
          <button
            key={id}
            className={`nav-item${active === id ? " active" : ""}`}
            onClick={() => onSelect(id)}
          >
            <Icon size={18} />
            <span>{label}</span>
          </button>
        ))}
      </div>
      <div className="sidebar-section">
        <div className="sidebar-heading">
          <span>Playlists</span>
          <button className="icon-btn small" aria-label="Neue Playlist" title="Neue Playlist">
            <Plus size={16} />
          </button>
        </div>
        <p className="sidebar-empty">Noch keine Playlists.</p>
      </div>
      {footer && <div className="sidebar-footer">{footer}</div>}
    </nav>
  );
}
