import { useState } from "react";
import { ArcaMark, Icon } from "./components/Icon";
import type { IconName } from "./components/Icon";
import { desktopData } from "./data/contract";
import type { AccountIdentity, DesktopData } from "./data/contract";
import { OwnerGenerationContext } from "./data/ownerGeneration";
import { useRelay } from "./data/useRelay";
import { useSignIn } from "./data/useSignIn";
import { Actions } from "./screens/actions/ActionsScreen";
import { Chat } from "./screens/Chat";
import { Library } from "./screens/Library";
import { Profile } from "./screens/Profile";
import { LanguageProvider, useLanguage } from "./strings/language";

const places = ["chat", "library", "actions", "profile"] as const;
type Place = typeof places[number];
// The sidebar order follows the Mac app; the actions glyph reuses an owned
// icon until a dedicated one is drawn.
const placeIcons: Record<Place, IconName> = { chat: "chat", library: "library", actions: "check", profile: "profile" };

export function App({ data = desktopData }: { data?: DesktopData }) {
  return <LanguageProvider><Shell data={data} /></LanguageProvider>;
}

function Shell({ data }: { data: DesktopData }) {
  const [place, setPlace] = useState<Place>("chat");
  const { t } = useLanguage();
  const signIn = useSignIn(data);
  const identity = signIn.state.status === "linked" ? signIn.state.identity : null;
  const openProfile = () => setPlace("profile");
  return (
    <OwnerGenerationContext.Provider value={signIn.ownerGeneration}>
    <div className="shell">
      <aside className="sidebar">
        <div className="brand"><ArcaMark /><span>{t("product")}</span></div>
        <nav className="primary-nav" aria-label={t("primaryNavigation")}>
          {places.map((location) => (
            <button key={location} type="button" aria-current={place === location ? "page" : undefined}
              className="nav-button" aria-label={t(location)} title={t(location)} onClick={() => setPlace(location)}>
              <Icon name={placeIcons[location]} /><span>{t(location)}</span>
            </button>
          ))}
        </nav>
      </aside>
      <main className="workspace">
        {identity ? <LinkedWorkspace key={JSON.stringify([identity.userId, identity.organizationId])}
          data={data} signIn={signIn} place={place} openProfile={openProfile} identity={identity} />
          : <Workspace data={data} signIn={signIn} place={place} openProfile={openProfile} relay={null} />}
      </main>
    </div>
    </OwnerGenerationContext.Provider>
  );
}

type WorkspaceProps = { data: DesktopData; signIn: ReturnType<typeof useSignIn>; place: Place; openProfile: () => void };

function LinkedWorkspace(props: WorkspaceProps & { identity: AccountIdentity }) {
  const relay = useRelay(props.data, props.signIn, props.identity);
  return <Workspace {...props} relay={relay} />;
}

function Workspace({ data, signIn, place, openProfile, relay }: WorkspaceProps & { relay: ReturnType<typeof useRelay> | null }) {
  switch (place) {
    case "chat": return <Chat data={data} openProfile={relay ? undefined : openProfile} />;
    case "library": return <Library data={data} relay={relay} openProfile={openProfile} />;
    // The actions view is keyed by the authoritative owner generation so a change
    // retires its list, selection and detail like a fresh mount.
    case "actions": return <Actions key={signIn.ownerGeneration} desktop={data} />;
    case "profile": return <Profile signIn={signIn} relay={relay} />;
  }
}
