import { createRoot } from "react-dom/client";
import { AppearanceProvider } from "../src/design/appearance";
import { LanguageProvider } from "../src/strings/language";
import { MemoryWiki } from "../src/screens/MemoryWiki";
import { fixtureData } from "../src/test/fixtures";
import type { MemoryEntryRow } from "../src/data/memory";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";
import "../src/styles/swift-library.css";

const query = new URLSearchParams(location.search);
localStorage.setItem("appLanguage", query.get("lang") === "ko" ? "ko" : "en");
localStorage.setItem("arcaAppearance", query.get("theme") === "dark" ? "dark" : "light");
const entry = (id: string, name: string): MemoryEntryRow => ({ id, name, kind: "person", lastAt: null, role: null, org: null });
const remy = entry("remy", "Remy Cole");
const short = entry("short", "Remy");
const jordan = entry("jordan", "Jordan Bell");
let joined: MemoryEntryRow | undefined;
let dismissed = false;
let sequence = 1;
const data = fixtureData({
  memoryIndex: async () => ({ ownerId: "owner", entries: [remy, short, jordan].filter((person) => person.id !== joined?.id), promises: [], decisions: [] }),
  memorySequence: async () => sequence,
  memoryEntity: async () => ({ entity: remy, facts: [], history: [], owedBy: [], owedTo: [], events: [], links: [] }),
  memorySearch: async () => ({ claims: [] }),
  personIdentity: async () => ({ suggestion: joined || dismissed ? null : short, aliases: joined ? [joined.name] : [], undo: joined ? 1 : null }),
  reviewPerson: async (id, review) => {
    if (review.action === "dismiss") dismissed = true;
    else joined = review.action === "join" ? [short, jordan].find((person) => person.id === review.other) : undefined;
    sequence++;
    return { id };
  },
});

createRoot(document.querySelector("#root")!).render(
  <AppearanceProvider><LanguageProvider><MemoryWiki data={data} initialPersonId={remy.id} /></LanguageProvider></AppearanceProvider>,
);
