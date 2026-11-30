import { REACTION_EMOJI, REACTION_LABELS, brainLabel } from "../data/brain";
import type { MessageRef, ReactionEmoji, ReactionOperation } from "../data/brain";
import { useLanguage } from "../strings/language";
import "../styles/gestures.css";

// Emoji-to-Action row for one ARCA answer. Hidden until the surrounding
// message row (or the bar itself) is hovered, until focused, or until the
// parent marks it data-visible. Clicking an inactive emoji adds the reaction,
// clicking the active one withdraws it.
export function EmojiReactionBar({ message, active, onReact, visible }: {
  message: MessageRef;
  active?: ReactionEmoji | null;
  onReact: (emoji: ReactionEmoji, operation: ReactionOperation, message: MessageRef) => void;
  visible?: boolean;
}) {
  const { lang } = useLanguage();
  return (
    <div
      className="gesture-reaction-bar"
      role="toolbar"
      aria-label={brainLabel("reactionBar", lang)}
      data-visible={visible || undefined}
    >
      {REACTION_EMOJI.map((emoji) => (
        <button
          key={emoji}
          type="button"
          className="gesture-reaction"
          aria-pressed={active === emoji}
          aria-label={REACTION_LABELS[emoji][lang]}
          title={REACTION_LABELS[emoji][lang]}
          onClick={() => onReact(emoji, active === emoji ? "remove" : "add", message)}
        >
          {emoji}
        </button>
      ))}
    </div>
  );
}
