// Visual proof for Settings → Recording & notes: the meeting notes model and the AI Gateway address
// form. Synthetic providers and settings only, no daemon. Params: scene=default|remote|failed,
// theme=light|dark, lang=en|ko.
import { createRoot } from "react-dom/client";
import { Profile } from "../src/screens/Profile";
import { useSignIn } from "../src/data/useSignIn";
import { requestSettingsSection } from "../src/data/settingsNav";
import { AppearanceProvider } from "../src/design/appearance";
import { LanguageProvider } from "../src/strings/language";
import type { ChatProvider } from "../src/data/contract";
import type { LocalMeetings, MeetingGateway, MeetingModel } from "../src/data/localMeetings";
import { fixtureData } from "../src/test/fixtures";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";

const params = new URLSearchParams(location.search);
const scene = params.get("scene") ?? "default";
localStorage.setItem("appLanguage", params.get("lang") === "ko" ? "ko" : "en");
localStorage.setItem("arcaAppearance", params.get("theme") === "dark" ? "dark" : "light");

const remote = scene !== "default";
const studio = "http://studio.tailnet.example:8787";
const model = { id: "gpt-6.2-astra", name: "GPT-6.2 Astra", reasoningLevels: [], speedTiers: [] };
const providers: ChatProvider[] = [
  { id: "codex", name: "Codex", available: true, subscription: true, meetingGateway: false, meetingSubscription: true,
    authStatus: "authenticated", accessModes: [], models: [{ ...model, id: "gpt-6.2-sol", name: "GPT-6.2 Sol" }] },
  { id: "studio-gateway", name: remote ? "Studio gateway" : "Local gateway", available: true, subscription: false,
    meetingGateway: true, meetingSubscription: false, authStatus: "authenticated", accessModes: [],
    models: [{ ...model, meetingGateway: true }] },
];
const gateway: MeetingGateway = remote ? { origin: studio, custom: true, hasToken: true }
  : { origin: "http://127.0.0.1:8787", custom: false, hasToken: false };
let noteModel: MeetingModel | null = remote ? { provider: "studio-gateway", model: model.id, allowMetered: true } : null;
const localMeetings: LocalMeetings = {
  model: async () => noteModel,
  setModel: async (choice) => (noteModel = choice),
  gateway: async () => gateway,
  setGateway: async () => { if (scene === "failed") throw new Error("synthetic failure"); return gateway; },
  automatic: async () => true,
  setAutomatic: async (on) => on,
  list: async () => ({ meetings: [], promises: [] }),
  detail: async () => { throw new Error("unused"); },
  import: async () => { throw new Error("unused"); },
  retry: async () => "",
  resummarize: async () => false,
};
const data = fixtureData({ localMeetings, listChatProviders: async () => providers, providerAction: async () => null });

function Settings() {
  const signIn = useSignIn(data);
  return <Profile data={data} signIn={signIn} relay={null} initialSection="settings" />;
}

requestSettingsSection("recording");
createRoot(document.getElementById("root")!).render(
  <AppearanceProvider><LanguageProvider><div className="fixture-frame"><Settings /></div></LanguageProvider></AppearanceProvider>,
);

// Ready once the gateway form has loaded; the failed scene also submits once.
const ready = setInterval(() => {
  const address = document.querySelector<HTMLInputElement>(".meeting-gateway-setting input[type=url]");
  if (!address || address.disabled) return;
  clearInterval(ready);
  address.closest("details")!.open = true;
  if (scene === "failed") {
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    set.call(address, "http://studio.local:8787");
    address.dispatchEvent(new Event("input", { bubbles: true }));
    document.querySelector<HTMLButtonElement>(".meeting-gateway-actions button[type=submit]")!.click();
  }
  setTimeout(() => {
    document.querySelector(".meeting-gateway-setting")?.scrollIntoView({ block: "center" });
    document.body.dataset.ready = "1";
  }, 400);
}, 50);
