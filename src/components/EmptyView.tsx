import type { LucideIcon } from "lucide-react";

interface Props {
  title: string;
  hint: string;
  icon: LucideIcon;
}

export function EmptyView({ title, hint, icon: Icon }: Props) {
  return (
    <section className="view">
      <h1 className="view-title">{title}</h1>
      <div className="empty">
        <Icon size={48} strokeWidth={1.25} />
        <p>{hint}</p>
      </div>
    </section>
  );
}
