// Visual proof fixture for the seasonal composer edge. Params: season=spring|summer|autumn|winter,
// theme=light|dark, lang=en|ko. Served by vite like plain-chat.html; no vitest stub needed.
import { createRoot } from "react-dom/client";
import { Composer } from "../src/components/Composer";
import { saveSeasonal } from "../src/data/season";
import type { SeasonChoice } from "../src/data/season";
import { LanguageProvider } from "../src/strings/language";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";
import "../src/styles/swift-chat.css";

const params = new URLSearchParams(window.location.search);
const season = (params.get("season") ?? "auto") as SeasonChoice;
if (params.get("theme")) document.documentElement.dataset.appearance = params.get("theme")!;
localStorage.setItem("appLanguage", params.get("lang") === "ko" ? "ko" : "en");
saveSeasonal({ on: true, choice: season });
createRoot(document.getElementById("root")!).render(
  <LanguageProvider><div className="chat-composer-area" style={{ width: "min(100%, 728px)", margin: "0 auto", paddingTop: 120 }}>
    <Composer onSend={() => {}} leading={<button type="button" className="plan-toggle">Plan</button>} /></div></LanguageProvider>);
