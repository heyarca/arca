import type { Translate } from "../strings/catalog";
import type { ChatThread } from "./contract";

/** The shell refuses to share a longer text (`arca:share-text`). */
const MAX_CHARS = 100_000;
/** Arca draws its own blocks (choices, splits, notes) as cards; anywhere else they are raw JSON. */
const ARCA_BLOCK = /\n*```arca-[\w-]+\n[\s\S]*?```\s*/g;

/** A whole chat as text a person can read anywhere: its title, then who said what. */
export function chatAsText(thread: Pick<ChatThread, "title" | "messages">, t: Translate): string {
  const turns = thread.messages.flatMap((message) => {
    const said = message.markdown.replace(ARCA_BLOCK, "\n").trim();
    // A follow-up Arca sent itself, work it handed over, or a note from another chat is stored as a user turn.
    const mine = message.role === "user" && !message.sender && !message.note && !message.handedOff;
    return said ? [`**${t(mine ? "me" : "product")}:** ${said}`] : [];
  });
  const text = [`# ${thread.title || t("newChat")}`, ...turns, `— ${t("threadTextFrom")}`].join("\n\n");
  return text.length > MAX_CHARS ? text.slice(0, MAX_CHARS - 1) + "…" : text;
}
