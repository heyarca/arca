import { invoke } from "@tauri-apps/api/core";
import { createRoot } from "react-dom/client";
import { MarkdownContent } from "../src/components/MarkdownContent";
import { desktopData } from "../src/data/contract";
import { LanguageProvider } from "../src/strings/language";

const probe = {
  evidence: () => invoke("security_evidence"),
  mount(source: string) {
    const container = document.createElement("section");
    container.id = "markdown-security-fixture";
    document.body.prepend(container);
    createRoot(container).render(
      <LanguageProvider>
        <MarkdownContent source={source} variant="chat" data={desktopData} />
      </LanguageProvider>,
    );
  },
};

Object.assign(window, { arcaMarkdownAudit: probe });
