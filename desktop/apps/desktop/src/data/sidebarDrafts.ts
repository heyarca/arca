// Which threads hold text in their composer that was never sent, so the sidebar can say "Draft" (T3 shows
// unsent drafts on the row). Kept in memory with the composer's own drafts; a reload clears both.
import { useSyncExternalStore } from "react";

let drafts: ReadonlySet<string> = new Set();
const listeners = new Set<() => void>();

/** The composer of `threadId` now holds `text`; an empty text clears the mark. */
export function noteDraft(threadId: string | null, text: string) {
  if (!threadId || drafts.has(threadId) === (text.trim().length > 0)) return;
  const next = new Set(drafts);
  if (text.trim()) next.add(threadId); else next.delete(threadId);
  drafts = next;
  for (const listener of listeners) listener();
}

export const useDraftThreads = () => useSyncExternalStore((listener) => { listeners.add(listener); return () => { listeners.delete(listener); }; }, () => drafts, () => drafts);

/** Files dropped on a sidebar row travel to the composer of that thread through this event. */
export const DROP_FILES_EVENT = "arca:drop-files";
export const dropFiles = (threadId: string, files: File[]) => window.dispatchEvent(new CustomEvent(DROP_FILES_EVENT, { detail: { threadId, files } }));

/** Files for the new-chat composer (dropped on the notch); the composer takes them once it is open. */
let newChatFiles: File[] = [];
export const NEW_CHAT_FILES_EVENT = "arca:new-chat-files";
export function queueNewChatFiles(files: File[]) {
  newChatFiles = [...newChatFiles, ...files];
  window.dispatchEvent(new Event(NEW_CHAT_FILES_EVENT));
}
export function takeNewChatFiles() {
  const files = newChatFiles;
  newChatFiles = [];
  return files;
}
