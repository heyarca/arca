import { useState } from "react";
import { PREDICATE_LABELS, brainLabel } from "../data/brain";
import type { BrainData, Fact } from "../data/brain";
import { PersonToken } from "./PersonToken";
import { useLanguage } from "../strings/language";
import "../styles/dossier.css";

// Compact inline card for a fact Arca committed mid-conversation: sits in the
// chat stream, links the person name into the dossier drawer, carries the AI
// badge with its provenance, and offers undo (closing the claim version).
export function ChatFactCard({ brain, fact, personId, personName, sourceLabel, onUndo }: {
  brain: BrainData;
  fact: Fact;
  personId: string;
  personName: string;
  sourceLabel?: string;
  onUndo?: () => void;
}) {
  const { lang } = useLanguage();
  const [undone, setUndone] = useState(false);

  const undo = async () => {
    await brain.closeClaim({ claimId: fact.id, validTo: new Date().toISOString() });
    setUndone(true);
    onUndo?.();
  };

  return (
    <div className="chat-fact-card" role="status">
      <PersonToken personId={personId} name={personName} />
      <span className="chat-fact-card-change">
        {`${PREDICATE_LABELS[fact.predicate][lang]} ${brainLabel("updatedTo", lang)} ${fact.value}`}
      </span>
      {fact.source === "ai" && (
        <span className="dossier-badge" title={brainLabel("aiDerived", lang)}>
          {brainLabel("aiBadge", lang)}
        </span>
      )}
      <span className="chat-fact-card-meta">
        {`${brainLabel("factSource", lang)} ${sourceLabel ?? brainLabel("sourceThisConversation", lang)}`}
      </span>
      <button type="button" className="dossier-mini-button" onClick={undo} disabled={undone}>
        {undone ? brainLabel("undone", lang) : brainLabel("undo", lang)}
      </button>
    </div>
  );
}
