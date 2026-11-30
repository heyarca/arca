import type { ReactNode } from "react";
import { Icon } from "../../components/Icon";
import type { SymbolName } from "./symbols";
import { LocalSymbol } from "./symbols";

/*
 * The shared chrome of the Swift Mac local pages (ArcaCraftComponents.swift):
 * the centered glass title pill, 43pt round header buttons, the glass capsule
 * action pill, and the surface info/list cards with their measured paddings.
 * All dimensions are the literal source values.
 */

export function TitlePill({ children }: { children: ReactNode }) {
  return <span className="local-ui-title-pill">{children}</span>;
}

export function RoundButton({ name, label, onClick, disabled, disabledReason }: {
  name: SymbolName | "chevron-left" | "chevron-right";
  label: string;
  onClick?: () => void;
  disabled?: boolean;
  disabledReason?: string;
}) {
  return (
    <button type="button" className="local-ui-round-button" aria-label={label} title={disabled ? disabledReason : label}
      disabled={disabled} onClick={onClick}>
      <RoundGlyph name={name} />
    </button>
  );
}

function RoundGlyph({ name }: { name: SymbolName | "chevron-left" | "chevron-right" }) {
  if (name === "chevron-left") {
    return <span className="local-ui-round-glyph"><Icon name="back" /></span>;
  }
  if (name === "chevron-right") {
    return <span className="local-ui-round-glyph"><Icon name="chevron" /></span>;
  }
  return <LocalSymbol name={name} size={name === "search" ? 17.5 : 20} />;
}

export function GlassPillButton({ label, onClick, disabled, disabledReason }: {
  label: string;
  onClick?: () => void;
  disabled?: boolean;
  disabledReason?: string;
}) {
  return (
    <button type="button" className="local-ui-glass-pill" title={disabled ? disabledReason : undefined}
      aria-description={disabled ? disabledReason : undefined} disabled={disabled} onClick={onClick}>
      {label}
    </button>
  );
}

export function InfoCard({ children, className }: { children: ReactNode; className?: string }) {
  return <section className={className ? `local-ui-info-card ${className}` : "local-ui-info-card"}>{children}</section>;
}

export function ListCard({ children }: { children: ReactNode }) {
  return <section className="local-ui-list-card">{children}</section>;
}

export function CardTitle({ glyph, title, detail }: { glyph?: ReactNode; title: string; detail?: string | null }) {
  return (
    <div className="local-ui-card-title">
      {glyph}
      <h3>{title}</h3>
      {detail ? <span className="local-ui-card-title-detail">{detail}</span> : null}
    </div>
  );
}

/** The inset capsule action of an action card (ArcaInsetPill, minHeight 50). */
export function InsetPill({ children, onClick, disabled, disabledReason }: {
  children: ReactNode;
  onClick?: () => void;
  disabled?: boolean;
  disabledReason?: string;
}) {
  return (
    <button type="button" className="local-ui-inset-pill" title={disabled ? disabledReason : undefined}
      aria-description={disabled ? disabledReason : undefined} disabled={disabled} onClick={onClick}>
      {children}
    </button>
  );
}
