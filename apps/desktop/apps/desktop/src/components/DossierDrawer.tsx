import { createContext, useContext, useEffect, useState } from "react";
import type { ReactNode } from "react";
import { Icon } from "../components/Icon";
import { brainLabel } from "../data/brain";
import type { BrainData } from "../data/brain";
import { useLanguage } from "../strings/language";
import { Dossier } from "../screens/Dossier";
import "../styles/dossier.css";

// Right-side dossier drawer: opens over the current view (chat, library note,
// meeting transcript) while that content stays visible and interactive on the
// left. ESC, the close button, or the back control closes it; a dim backdrop
// is optional and off by default.
export function DossierDrawer({ brain, personId, open, onClose, dim = false }: {
  brain: BrainData;
  personId: string | null;
  open: boolean;
  onClose: () => void;
  dim?: boolean;
}) {
  const { lang } = useLanguage();

  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!open) return null;
  return (
    <div className="dossier-drawer-root" data-dim={dim || undefined}>
      {dim && <div className="dossier-drawer-backdrop" aria-hidden="true" onClick={onClose} />}
      <aside className="dossier-drawer" role="dialog" aria-label={brainLabel("drawerLabel", lang)}>
        <button type="button" className="dossier-drawer-close" onClick={onClose} aria-label={brainLabel("drawerClose", lang)}>
          <Icon name="close" />
        </button>
        <Dossier brain={brain} personId={personId} onBack={onClose} />
      </aside>
    </div>
  );
}

// Shared plumbing so a person name anywhere (chat message, library note,
// meeting transcript) opens the same drawer. Hosts wrap their view; tokens
// render as plain text when no host is present.
const DrawerContext = createContext<{ open: (personId: string) => void } | null>(null);

export function useDossierDrawer() {
  return useContext(DrawerContext);
}

export function DossierDrawerHost({ brain, dim, children }: {
  brain: BrainData;
  dim?: boolean;
  children: ReactNode;
}) {
  const [personId, setPersonId] = useState<string | null>(null);
  return (
    <DrawerContext.Provider value={{ open: setPersonId }}>
      {children}
      <DossierDrawer brain={brain} personId={personId} open={personId !== null} onClose={() => setPersonId(null)} dim={dim} />
    </DrawerContext.Provider>
  );
}
