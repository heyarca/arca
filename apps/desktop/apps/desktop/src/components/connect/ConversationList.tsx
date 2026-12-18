import { ArcaAvatar, InitialAvatar } from "../arcaWear";
import { lastMessage, listTime, previewLine, unreadCount } from "../../data/connect";
import type { Conversation } from "../../data/connect";
import { useCopy } from "../../strings/connectCopy";
import { useLanguage } from "../../strings/language";

/** The left pane's rows: each person's Arca as the avatar, their last message, an unread count and an online dot. */
export function ConversationList({ conversations, selectedId, onSelect, now }: {
  conversations: Conversation[]; selectedId: string | null; onSelect: (id: string) => void; now: Date;
}) {
  const copy = useCopy();
  const { lang, t } = useLanguage();
  const labels = {
    note: copy("sharedNote"), promise: copy("sharedPromise"), skill: copy("sharedSkill"), excerpt: copy("sharedExcerpt"),
    file: copy("file"), photo: copy("photo"), you: copy("you"),
  };
  return (
    <ul className="cm-rows">
      {conversations.map((conversation) => {
        const last = lastMessage(conversation);
        const unread = unreadCount(conversation);
        const { peer } = conversation;
        return (
          <li key={conversation.id}>
            <button type="button" className="cm-row" aria-current={selectedId === conversation.id ? "true" : undefined} data-unread={unread > 0 || undefined}
              onClick={() => onSelect(conversation.id)}>
              <ArcaAvatar wear={peer.wear} colorId={peer.color} px={46} online={peer.online} />
              <span className="cm-row-text">
                <span className="cm-row-top">
                  <span className="cm-row-name">{peer.name}</span>
                  {last && <time className="cm-row-time" dateTime={last.at}>{listTime(last.at, now, lang, t("yesterday"))}</time>}
                </span>
                <span className="cm-row-bottom">
                  {conversation.typing ? <span className="cm-row-typing">{copy("typing")}</span> : <span className="cm-row-preview">{previewLine(last, labels)}</span>}
                  {unread > 0 && <span className="cm-badge" role="img" aria-label={copy("unread", { count: unread })}>{unread}</span>}
                </span>
              </span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}

/** Someone Arca knows from meetings who has no Arca here: an initial and an Invite that only copies text. */
export function PersonRows({ people, onInvite, copiedId }: {
  people: { id: string; name: string; detail: string | null; openPromises: number }[]; onInvite: (person: { id: string; name: string }) => void; copiedId: string | null;
}) {
  const copy = useCopy();
  const { t } = useLanguage();
  return (
    <ul className="cm-rows cm-people">
      {people.map((person) => (
        <li key={person.id} className="cm-person">
          <InitialAvatar name={person.name} px={40} />
          <span className="cm-row-text">
            <span className="cm-row-name">{person.name}</span>
            {person.detail && <span className="cm-row-preview">{person.detail}</span>}
            {person.openPromises > 0 && <span className="cm-row-preview">{t("connectOpenPromises").replace("{count}", String(person.openPromises))}</span>}
          </span>
          <button type="button" className="cm-pill" onClick={() => onInvite(person)} aria-label={`${copy("invite")}: ${person.name}`}>
            {copiedId === person.id ? copy("copied") : copy("invite")}
          </button>
        </li>
      ))}
    </ul>
  );
}
