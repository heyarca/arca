import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { LanguageProvider } from "./strings/language";
import "./design/fonts.css";
import "./design/tokens.css";
import "./design/base.css";
import "./design/screens.css";
import "./design/content.css";

const root = document.getElementById("root");
if (!root) throw new Error("The application root is missing.");

const appRoot = createRoot(root);
const renderApp = () => appRoot.render(<StrictMode><App /></StrictMode>);

if (import.meta.env.MODE === "e2e") {
  const harnessRoute = "#ime-harness";
  async function renderRoute() {
    if (window.location.hash === "#ui-fixture") {
      appRoot.render(null);
      const { UiFixture } = await import("../e2e/ui-fixture");
      if (window.location.hash === "#ui-fixture") appRoot.render(<StrictMode><UiFixture /></StrictMode>);
      return;
    }
    if (window.location.hash !== harnessRoute) {
      renderApp();
      return;
    }
    appRoot.render(null);
    const { ImeHarness } = await import("./harness/ImeHarness");
    if (window.location.hash === harnessRoute) {
      appRoot.render(<StrictMode><LanguageProvider><ImeHarness /></LanguageProvider></StrictMode>);
    }
  }
  window.addEventListener("hashchange", () => { void renderRoute(); });
  void renderRoute();
} else {
  renderApp();
}
