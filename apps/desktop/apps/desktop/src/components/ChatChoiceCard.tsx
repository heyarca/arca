import { useState } from "react";
import type { ChatChoice } from "../data/chatChoice";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import "../styles/chat-choice.css";

export function ChatChoiceCard({ card, onChoose, disabled = false }: { card: ChatChoice; onChoose: (text: string) => Promise<boolean>; disabled?: boolean }) {
  const { t } = useLanguage();
  const [selected, setSelected] = useState<number | null>(null);
  const title = card.kind === "choices" ? card.title || t("chatChoices") : t("chatRecommendedAction");
  const options = card.kind === "choices" ? card.options : [card.option];
  return <section className="chat-choice" data-kind={card.kind} aria-label={title}>
    <h3>{card.kind === "action" && <Icon name="info" />}{title}</h3>
    <div className="chat-choice-options">
      {options.map((option, index) => <button type="button" key={index} disabled={disabled || selected !== null}
        data-chosen={selected === index || undefined} onClick={async () => {
          setSelected(index);
          try { if (await onChoose(option.reply)) return; } catch { /* keep the option available */ }
          setSelected(null);
        }}>
        <span className="chat-choice-icon" aria-hidden="true">{option.icon || <Icon name={card.kind === "action" ? "forward" : "note"} />}</span>
        <span>{option.label}</span>
        {option.recommended && <span className="chat-choice-recommended" title={t("chatChoiceRecommended")} role="img" aria-label={t("chatChoiceRecommended")}><Icon name="thumbUp" /></span>}
        <Icon name={selected === index ? "check" : "chevron"} />
      </button>)}
    </div>
  </section>;
}
