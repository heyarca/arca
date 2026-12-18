import type { DesktopData } from "./contract";

/** Asks the local chat engine one question and returns the answer. It runs in a throwaway thread
 *  that is archived afterwards, so Connect never leaves a helper chat in the sidebar. The answer
 *  only ever lands in a draft the person edits or a private summary; nothing here sends a message. */
export async function askArca(data: DesktopData, prompt: string, onText?: (text: string) => void): Promise<string> {
  const thread = await data.createChatThread({ title: "Arca · Connect" });
  try {
    let streamed = "";
    const reply = await data.sendChatMessage(thread.id, prompt, (delta) => { streamed += delta; onText?.(streamed); });
    const text = (reply.markdown || streamed).trim();
    if (!text) throw new Error("Arca gave no answer");
    return text;
  } finally {
    void Promise.resolve(data.manageChatThread?.(thread.id, { action: "archive" })).catch(() => { /* it stays in the history; harmless */ });
  }
}
