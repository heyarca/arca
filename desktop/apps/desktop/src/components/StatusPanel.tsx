import type { ReactNode } from "react";
import { Icon } from "./Icon";
import type { IconName } from "./Icon";

export function StatusPanel({ title, detail, icon, children }: {
  title: string; detail?: string; icon: IconName; children?: ReactNode;
}) {
  return (
    <section className="status-panel">
      <div className="status-glyph"><Icon name={icon} /></div>
      <h2>{title}</h2>
      {detail && <p>{detail}</p>}
      {children}
    </section>
  );
}
