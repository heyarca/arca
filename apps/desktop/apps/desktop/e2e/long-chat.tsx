import { createRoot } from "react-dom/client";
import { Chat } from "../src/screens/Chat";
import { LanguageProvider } from "../src/strings/language";
import type { ChatActivity, ChatMessage, ChatThread } from "../src/data/contract";
import { fixtureData } from "../src/test/fixtures";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";

const title = "Long chat benchmark";
const searchTerm = "offscreen benchmark phrase";
const createdAt = (index: number) => new Date(1700000000000 + index * 60000).toISOString();
const messages: ChatMessage[] = Array.from({ length: 500 }, (_, index) => ({
  id: `message-${index}`,
  role: index % 2 ? "assistant" : "user",
  runId: `run-${Math.floor(index / 2)}`,
  createdAt: createdAt(index),
  markdown: index % 2 === 0 ? `Question ${index}: how should we verify the local changes?` + (index === 0 ? ` ${searchTerm}` : "")
    : `## Results ${index}\n\nThe **local check** passed. We reviewed the notes and compared the output.\n\n- Run the focused test.\n- Check the output for \`completed\`.\n\n`
      + (index % 4 === 1 ? "```ts\nconst result = items.filter(item => item.ready);\nreturn result.map(item => item.name);\n```" : ""),
}));
const activity: ChatActivity[] = messages.filter((_, index) => index % 4 === 1).map((message) => ({
  id: `work-${message.id}`, runId: message.runId, type: "command_execution", title: "pnpm test", status: "completed",
}));
let thread: ChatThread = { id: "long-chat", title, createdAt: createdAt(0), updatedAt: createdAt(499), messages, activity };
const data = fixtureData({
  listChatThreads: async () => [{ ...thread, messages: [], activity: [] }],
  readChatThread: async () => thread,
  searchChatThreads: async (query) => thread.messages.filter((message) => message.markdown.includes(query))
    .map((message) => ({ threadId: thread.id, snippet: message.markdown, source: message.role })),
  readMarkdownFile: async (path) => ({ path, markdown: "# Synthetic file", mtimeMs: 0 }),
  sendChatMessage: async (_id, text, onDelta, _selection, _onActivity, _onDispatched, messageId) => {
    const reply: ChatMessage = { id: "completed-reply", role: "assistant", markdown: "", createdAt: createdAt(501) };
    for (let index = 1; index <= 48; index++) {
      await new Promise((resolve) => setTimeout(resolve, 20));
      const delta = ` token-${index}`;
      onDelta(delta);
      reply.markdown += delta;
    }
    thread = { ...thread, messages: [...thread.messages,
      { id: messageId ?? "prompt", role: "user", markdown: text, createdAt: createdAt(500) }, reply] };
    return reply;
  },
});

localStorage.setItem("arcaAiSetupSeen", "dismissed");
localStorage.setItem("appLanguage", "en");
createRoot(document.getElementById("root")!).render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
