import { useEffect, useMemo, useRef } from "react";
import type { ChatThread, DesktopData } from "../../data/contract";
import { useTalk } from "./useTalk";

// Talk from the notch: the overlay there is only the character. This runs the same voice session as
// the composer's Talk button, against the main chat: project work it hands off becomes a main chat
// turn. The phase goes back to the overlay.
export function useNotchTalk(data: DesktopData, main: ChatThread | undefined) {
  const notch = data.system?.notch;
  const mainId = main?.id;
  const selection = useMemo(() => main?.provider ? { provider: main.provider, ...(main.model ? { model: main.model } : {}) } : undefined,
    [main?.provider, main?.model]);
  const talk = useTalk(data.talk, 0, async (text, callbacks) => {
    if (!mainId) return false;
    try {
      const reply = await data.sendChatMessage(mainId, text, () => {}, { subscriptionOnly: true, talkTurn: true, captain: true },
        undefined, callbacks.onDispatched);
      callbacks.onCompleted(reply.markdown);
      return true;
    } catch { return false; }
  }, false, selection, false);
  const live = useRef(talk);
  live.current = talk;

  useEffect(() => notch?.onTalk?.((on) => {
    if (!data.talk) { if (on) notch.setTalkPhase?.("error"); return; }
    const current = live.current;
    if (on && !current.phase) void current.toggle();
    else if (!on && current.phase) current.stop();
  }), [notch, data.talk]);

  useEffect(() => { notch?.setTalkPhase?.(talk.phase ?? (talk.error ? "error" : "idle")); }, [notch, talk.phase, talk.error]);
  useEffect(() => { notch?.setMain?.(mainId ?? null); }, [notch, mainId]);
}
