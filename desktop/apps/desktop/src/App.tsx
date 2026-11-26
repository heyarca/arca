import { useState } from "react";
import { ArcaMark, Icon } from "./components/Icon";
import { desktopData } from "./data/contract";
import type { AccountIdentity, DesktopData } from "./data/contract";
import { useRelay } from "./data/useRelay";
import { useSignIn } from "./data/useSignIn";
import { Chat } from "./screens/Chat";
import { Library } from "./screens/Library";
import { Profile } from "./screens/Profile";
import { LanguageProvider, useLanguage } from "./strings/language";

const places = ["chat", "library", "profile"] as const;
type Place = typeof places[number];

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
    <div className="shell">
      <aside className="sidebar">
        <div className="brand"><ArcaMark /><span>{t("product")}</span></div>
        <nav className="primary-nav" aria-label={t("primaryNavigation")}>
          {places.map((location) => (
            <button key={location} type="button" aria-current={place === location ? "page" : undefined}
              className="nav-button" aria-label={t(location)} title={t(location)} onClick={() => setPlace(location)}>
              <Icon name={location} /><span>{t(location)}</span>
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
    case "profile": return <Profile data={data} signIn={signIn} relay={relay} />;
  }
}
