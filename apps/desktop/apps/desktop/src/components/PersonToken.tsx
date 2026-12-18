import { useDossierDrawer } from "./DossierDrawer";
import { useLanguage } from "../strings/language";
import { brainLabel } from "../data/brain";

// Clickable person-name token for note bodies, transcripts, and chat
// messages: underlines on hover and opens the shared dossier drawer. Falls
// back to plain text when the view has no drawer host.
export function PersonToken({ personId, name }: { personId: string; name: string }) {
  const { lang } = useLanguage();
  const drawer = useDossierDrawer();
  if (!drawer) return <span className="person-token-text">{name}</span>;
  return (
    <button
      type="button"
      className="person-token"
      title={brainLabel("drawerLabel", lang)}
      onClick={() => drawer.open(personId)}
    >
      {name}
    </button>
  );
}
