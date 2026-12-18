import { useCallback, useEffect, useRef, useState } from "react";
import type { FormEvent, ReactNode } from "react";
import { ArcaPet } from "../components/ArcaPet";
import { Icon } from "../components/Icon";
import { Select, SelectItem } from "../components/Select";
import {
  ALIAS_KIND_LABELS,
  CHANNEL_LABELS,
  ENTITY_KIND_LABELS,
  PREDICATE_LABELS,
  PROMISE_STATE_LABELS,
  brainLabel,
  evidenceCiteLabel,
  factNeedsConfirmation,
  factValidityLabel,
  formatDay,
  primaryEvidence,
  promiseDueLabel,
  promiseIsOverdue,
  todayIso,
} from "../data/brain";
import type { AliasKind, BrainLabelKey } from "../data/brain";
import type { PersonChange } from "../data/brain";
import { usePersonChanges } from "../data/brainLive";
import type {
  AddClaimCommand,
  BrainData,
  DossierLink,
  DossierTask,
  Evidence,
  Fact,
  MutualPromise,
  PersonDossier,
  PersonSummary,
  RecentConversation,
} from "../data/brain";
import { useLanguage } from "../strings/language";
import "../styles/dossier.css";

type DossierSnapshot =
  | { status: "loading" }
  | { status: "error" }
  | { status: "ready"; dossier: PersonDossier | null };

// The 50ms Living Dossier (docs/architecture/v3/RELATIONSHIP-OS.md): one wiki
// page per person, sections in reading order — current tasks, recent
// conversations, mutual promises, changed info, related people & projects.
// Every fact carries an openable source citation, both time axes (effectivity
// vs. when Arca learned it), and inline editing that writes new claim versions
// through the brain commands.
export function Dossier({ brain, personId, onBack, onOpenEntity, onAddFromMeeting, onOpenThread, onOpenMeeting }: {
  brain: BrainData;
  personId: string | null;
  onBack: () => void;
  onOpenEntity?: (entityId: string) => void;
  onAddFromMeeting?: () => void;
  onOpenThread?: (threadId: string) => void;
  onOpenMeeting?: (meetingId: string) => void;
}) {
  const editable = !brain.readOnly;
  const { lang, t } = useLanguage();
  const [snapshot, setSnapshot] = useState<DossierSnapshot>({ status: "loading" });
  const [people, setPeople] = useState<PersonSummary[]>([]);
  const [version, setVersion] = useState(0);
  const [freshIds, setFreshIds] = useState<ReadonlySet<string>>(new Set());
  const reload = useCallback(() => setVersion((current) => current + 1), []);

  // Live brain updates: rows committed for this person (by the viewer or by
  // Arca) animate in; no full-page refresh.
  const freshTimers = useRef(new Map<string, ReturnType<typeof setTimeout>>());
  const markFresh = useCallback((id: string) => {
    setFreshIds((current) => new Set(current).add(id));
    const existing = freshTimers.current.get(id);
    if (existing) clearTimeout(existing);
    freshTimers.current.set(id, setTimeout(() => {
      setFreshIds((current) => {
        const next = new Set(current);
        next.delete(id);
        return next;
      });
      freshTimers.current.delete(id);
    }, 2800));
  }, []);
  useEffect(() => () => {
    for (const timer of freshTimers.current.values()) clearTimeout(timer);
  }, []);
  const handlePersonChange = useCallback((change: PersonChange) => {
    if (change.kind === "fact") markFresh(change.fact.id);
    else if (change.kind === "promise") markFresh(change.promise.id);
    reload();
  }, [markFresh, reload]);
  usePersonChanges(brain, personId, handlePersonChange);

  useEffect(() => {
    if (personId === null) return;
    let current = true;
    // Stale-while-revalidate: the previous dossier stays on screen while an
    // edit reloads (first load shows the loading note instead).
    brain.getPersonDossier(personId).then(
      (dossier) => { if (current) setSnapshot({ status: "ready", dossier }); },
      () => { if (current) setSnapshot((prev) => (prev.status === "ready" ? prev : { status: "error" })); },
    );
    return () => { current = false; };
  }, [brain, personId, version]);

  useEffect(() => {
    if (snapshot.status !== "ready") return;
    let current = true;
    brain.listPeople().then((value) => { if (current) setPeople(value); }, () => { if (current) setPeople([]); });
    return () => { current = false; };
  }, [brain, snapshot]);

  const dossier = snapshot.status === "ready" ? snapshot.dossier : null;
  const empty = dossier !== null && dossier.facts.length === 0 && dossier.tasks.length === 0
    && dossier.conversations.length === 0 && dossier.promises.length === 0
    && dossier.changes.length === 0 && dossier.links.length === 0;

  if (personId === null || (snapshot.status === "ready" && (dossier === null || empty))) {
    return (
      <div className="dossier">
        <header className="dossier-header">
          <button type="button" className="dossier-back" onClick={onBack}>
            <Icon name="back" />
            <span>{brainLabel("back", lang)}</span>
          </button>
        </header>
        <div className="dossier-scroll">
          <div className="dossier-empty">
            <ArcaPet size="empty" />
            <h2>{brainLabel("emptyTitle", lang)}</h2>
            <p>{brainLabel("emptyHint", lang)}</p>
            <button
              type="button"
              className="dossier-cta"
              onClick={onAddFromMeeting}
              disabled={!onAddFromMeeting}
              title={onAddFromMeeting ? undefined : t("desktopLocalUnavailable")}
            >
              {brainLabel("addFromMeeting", lang)}
            </button>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="dossier">
      <header className="dossier-header">
        <button type="button" className="dossier-back" onClick={onBack}>
          <Icon name="back" />
          <span>{brainLabel("back", lang)}</span>
        </button>
        {dossier && (
          <div className="dossier-identity">
            <NameRow brain={brain} person={dossier.person} onChanged={reload} editable={editable} />
            {dossier.mergedInto && (
              <p className="dossier-times">
                <span>{`${brainLabel("mergedInto", lang)}: ${dossier.mergedInto}`}</span>
              </p>
            )}
            {dossier.facts.length > 0 && (
              <ul className="dossier-identity-facts">
                {dossier.facts.map((fact) => (
                  <FactRow key={fact.id} fact={fact} fresh={freshIds.has(fact.id)} brain={brain} subjectId={dossier.person.id} onChanged={reload} editable={editable} />
                ))}
              </ul>
            )}
          </div>
        )}
      </header>
      <div className="dossier-scroll">
        {snapshot.status === "loading" && (
          <p className="dossier-status-note" role="status">{brainLabel("loading", lang)}</p>
        )}
        {snapshot.status === "error" && (
          <div className="dossier-status-note" role="alert">
            <p>{brainLabel("loadError", lang)}</p>
            <button type="button" className="dossier-retry" onClick={reload}>
              {brainLabel("retry", lang)}
            </button>
          </div>
        )}
        {dossier !== null && (
          <div className="dossier-page">
            {dossier.tasks.length > 0 && (
              <DossierSection title={brainLabel("sectionTasks", lang)}>
                {dossier.tasks.map((task) => <TaskRow key={task.id} task={task} />)}
              </DossierSection>
            )}
            {dossier.conversations.length > 0 && (
              <DossierSection title={brainLabel(editable ? "sectionConversations" : "sectionEpisodes", lang)}>
                {dossier.conversations.map((conversation) => (
                  <ConversationRow key={conversation.eventId} conversation={conversation} onOpenThread={onOpenThread} onOpenMeeting={onOpenMeeting} />
                ))}
              </DossierSection>
            )}
            {dossier.promises.length > 0 && (
              <DossierSection title={brainLabel("sectionPromises", lang)}>
                {dossier.promises.map((promise) => <PromiseRow key={promise.id} promise={promise} fresh={freshIds.has(promise.id)} />)}
              </DossierSection>
            )}
            {dossier.changes.length > 0 && (
              <DossierSection title={brainLabel("sectionChanges", lang)}>
                {dossier.changes.map((fact) => (
                  <FactRow key={fact.id} fact={fact} fresh={freshIds.has(fact.id)} brain={brain} subjectId={dossier.person.id} onChanged={reload} editable={editable} />
                ))}
              </DossierSection>
            )}
            {dossier.links.length > 0 && (
              <DossierSection title={brainLabel("sectionLinks", lang)}>
                {dossier.links.map((link) => (
                  <LinkRow key={link.id} link={link} onOpen={onOpenEntity} />
                ))}
              </DossierSection>
            )}
            {editable && <AliasesCard dossier={dossier} brain={brain} onChanged={reload} />}
            {editable && <MergeCard dossier={dossier} people={people} brain={brain} onChanged={reload} />}
          </div>
        )}
      </div>
    </div>
  );
}

function DossierSection({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="dossier-section">
      <h2 className="dossier-section-title">{title}</h2>
      <ul className="dossier-cards">{children}</ul>
    </section>
  );
}

// Name editing: saves through updatePerson, which keeps the previous name as
// an alias so past references still resolve.
function NameRow({ brain, person, onChanged, editable = true }: {
  brain: BrainData;
  person: PersonSummary;
  onChanged: () => void;
  editable?: boolean;
}) {
  const { lang } = useLanguage();
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(person.displayName);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    await brain.updatePerson({ id: person.id, displayName: draft });
    setEditing(false);
    onChanged();
  };

  if (!editing) {
    return (
      <div className="dossier-name-row">
        <h1>{person.displayName}</h1>
        {editable && <button type="button" className="dossier-mini-button" aria-label={brainLabel("editName", lang)} onClick={() => setEditing(true)}>
          {brainLabel("edit", lang)}
        </button>}
        {person.affiliation && <span className="dossier-affiliation">{person.affiliation}</span>}
      </div>
    );
  }
  return (
    <form className="dossier-name-row" onSubmit={submit}>
      <input
        className="dossier-input"
        aria-label={brainLabel("editName", lang)}
        value={draft}
        autoFocus
        onChange={(event) => setDraft(event.currentTarget.value)}
      />
      <button type="submit" className="dossier-mini-button dossier-mini-button--strong" disabled={!draft.trim()}>
        {brainLabel("save", lang)}
      </button>
      <button type="button" className="dossier-mini-button" onClick={() => setEditing(false)}>
        {brainLabel("cancel", lang)}
      </button>
    </form>
  );
}

function FactRow({ fact, fresh = false, brain, subjectId, onChanged, editable = true }: {
  fact: Fact;
  fresh?: boolean;
  brain: BrainData;
  subjectId: string;
  onChanged: () => void;
  editable?: boolean;
}) {
  const { lang } = useLanguage();
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(fact.value);
  const [validFrom, setValidFrom] = useState(todayIso());

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const command: AddClaimCommand = { subjectId, predicate: fact.predicate, value: draft, validFrom: `${validFrom}T00:00:00Z`, source: "user" };
    await brain.addClaim(command);
    setEditing(false);
    onChanged();
  };

  if (editing) {
    return (
      <li className="dossier-card">
        <form className="dossier-fact-editor" onSubmit={submit}>
          <span className="dossier-card-label">{PREDICATE_LABELS[fact.predicate][lang]}</span>
          <input
            className="dossier-input"
            aria-label={PREDICATE_LABELS[fact.predicate][lang]}
            value={draft}
            autoFocus
            onChange={(event) => setDraft(event.currentTarget.value)}
          />
          <label className="dossier-date-field">
            <span>{brainLabel("effectiveFrom", lang)}</span>
            <input
              type="date"
              aria-label={brainLabel("effectiveFrom", lang)}
              value={validFrom}
              onChange={(event) => setValidFrom(event.currentTarget.value)}
            />
          </label>
          <div className="dossier-editor-actions">
            <button type="submit" className="dossier-mini-button dossier-mini-button--strong" disabled={!draft.trim() || !validFrom}>
              {brainLabel("save", lang)}
            </button>
            <button type="button" className="dossier-mini-button" onClick={() => setEditing(false)}>
              {brainLabel("cancel", lang)}
            </button>
          </div>
        </form>
      </li>
    );
  }

  return (
    <li className="dossier-card" data-testid="dossier-fact" data-fresh={fresh || undefined}>
      <div className="dossier-card-main">
        <span className="dossier-card-label">{PREDICATE_LABELS[fact.predicate][lang]}</span>
        <span className="dossier-card-value">{fact.value}</span>
        {factNeedsConfirmation(fact) && (
          <span className="dossier-badge">{brainLabel("needsConfirmation", lang)}</span>
        )}
        {fact.supersedesValue && (
          <span className="dossier-badge" title={`${brainLabel("previously", lang)}: ${fact.supersedesValue}`}>
            {brainLabel("edited", lang)}
          </span>
        )}
        {fact.source === "ai" && (
          <span className="dossier-badge" title={brainLabel("aiDerived", lang)}>
            {brainLabel("aiBadge", lang)}
          </span>
        )}
        {fresh && <span className="dossier-new-dot" aria-hidden="true" />}
        <SourceCite evidence={fact.evidence} />
        {editable && <button
          type="button"
          className="dossier-mini-button"
          aria-label={`${brainLabel("edit", lang)}: ${fact.value}`}
          onClick={() => {
            setDraft(fact.value);
            setValidFrom(todayIso());
            setEditing(true);
          }}
        >
          {brainLabel("edit", lang)}
        </button>}
      </div>
      <p className="dossier-times">
        <span>{`${brainLabel("valid", lang)}: ${factValidityLabel(fact, lang)}`}</span>
        <span>{`${brainLabel("learned", lang)}: ${formatDay(fact.learnedFrom, lang)}`}</span>
      </p>
    </li>
  );
}

function TaskRow({ task }: { task: DossierTask }) {
  const { lang } = useLanguage();
  return (
    <li className="dossier-card">
      <div className="dossier-card-main">
        <span className="dossier-card-title">{task.title}</span>
        <span className="dossier-card-note">
          {task.dueAt ? `${brainLabel("due", lang)} · ${formatDay(task.dueAt, lang)}` : brainLabel("dueUnknown", lang)}
        </span>
        <SourceCite evidence={task.evidence ? [task.evidence] : []} />
      </div>
    </li>
  );
}

function ConversationRow({ conversation, onOpenThread, onOpenMeeting }: {
  conversation: RecentConversation; onOpenThread?: (threadId: string) => void; onOpenMeeting?: (meetingId: string) => void;
}) {
  const { lang } = useLanguage();
  const { threadId, meetingId } = conversation;
  const open = meetingId && onOpenMeeting ? () => onOpenMeeting(meetingId) : threadId && onOpenThread ? () => onOpenThread(threadId) : null;
  const main = <>
    <span className="dossier-card-title">{conversation.title}</span>
    <span className="dossier-card-note">
      {`${CHANNEL_LABELS[conversation.channel][lang]} · ${formatDay(conversation.occurredAt, lang)}`}
    </span>
  </>;
  return (
    <li className="dossier-card" data-event-id={conversation.eventId}>
      {open
        ? <button type="button" className="dossier-card-main dossier-link" onClick={open}
          aria-label={`${brainLabel("conversationOpen", lang)}: ${conversation.title}`}>{main}</button>
        : <div className="dossier-card-main">{main}</div>}
      {conversation.quote && <p className="dossier-card-note">{conversation.quote}</p>}
    </li>
  );
}

function PromiseRow({ promise, fresh = false }: { promise: MutualPromise; fresh?: boolean }) {
  const { lang } = useLanguage();
  const directionKey: BrainLabelKey = promise.direction === "owedByMe" ? "owedByMe" : "owedToMe";
  return (
    <li className="dossier-card" data-direction={promise.direction} data-fresh={fresh || undefined}>
      <div className="dossier-card-main">
        <span className="dossier-badge" data-polarity={promise.state}>
          {PROMISE_STATE_LABELS[promise.state][lang]}
        </span>
        <span className="dossier-badge">{brainLabel(directionKey, lang)}</span>
        <span className="dossier-card-value">{promise.action}</span>
        <span className="dossier-card-note">{promiseDueLabel(promise, lang)}</span>
        {promiseIsOverdue(promise) && <span className="dossier-badge">{brainLabel("overdue", lang)}</span>}
        {fresh && <span className="dossier-new-dot" aria-hidden="true" />}
      </div>
      <SourceCite evidence={promise.evidence ? [promise.evidence] : []} />
    </li>
  );
}

function LinkRow({ link, onOpen }: { link: DossierLink; onOpen?: (entityId: string) => void }) {
  const { lang } = useLanguage();
  return (
    <li className="dossier-card">
      {onOpen ? (
        <button type="button" className="dossier-link" onClick={() => onOpen(link.id)}>
          <span className="dossier-card-value">{link.displayName}</span>
          <span className="dossier-badge">{ENTITY_KIND_LABELS[link.kind][lang]}</span>
        </button>
      ) : (
        <div className="dossier-card-main">
          <span className="dossier-card-value">{link.displayName}</span>
          <span className="dossier-badge">{ENTITY_KIND_LABELS[link.kind][lang]}</span>
        </div>
      )}
    </li>
  );
}

// Aliases & handles: add or delete rows that map other names to this person.
function AliasesCard({ dossier, brain, onChanged }: {
  dossier: PersonDossier;
  brain: BrainData;
  onChanged: () => void;
}) {
  const { lang } = useLanguage();
  const [draftKind, setDraftKind] = useState<AliasKind>("name");
  const [draftValue, setDraftValue] = useState("");

  const add = async () => {
    await brain.addAlias({ entityId: dossier.person.id, kind: draftKind, value: draftValue });
    setDraftValue("");
    onChanged();
  };

  return (
    <section className="dossier-section">
      <h2 className="dossier-section-title">{brainLabel("aliasesSection", lang)}</h2>
      <ul className="dossier-cards">
        {dossier.aliases.map((alias) => (
          <li key={alias.id} className="dossier-card dossier-inline-row">
            <span className="dossier-badge">{ALIAS_KIND_LABELS[alias.kind][lang]}</span>
            <span className="dossier-card-value">{alias.value}</span>
            <button
              type="button"
              className="dossier-icon-button"
              aria-label={`${brainLabel("aliasDelete", lang)}: ${alias.value}`}
              onClick={() => { void brain.removeAlias({ aliasId: alias.id }).then(onChanged); }}
            >
              <Icon name="close" />
            </button>
          </li>
        ))}
        <li className="dossier-card dossier-inline-row">
          <Select
            size="sm"
            aria-label={brainLabel("aliasesSection", lang)}
            selectedKey={draftKind}
            onSelectionChange={(key) => setDraftKind(key as AliasKind)}
          >
            {Object.keys(ALIAS_KIND_LABELS).map((kind) => (
              <SelectItem key={kind} id={kind}>{ALIAS_KIND_LABELS[kind as AliasKind][lang]}</SelectItem>
            ))}
          </Select>
          <input
            className="dossier-input"
            aria-label={brainLabel("aliasValue", lang)}
            placeholder={brainLabel("aliasValue", lang)}
            value={draftValue}
            onChange={(event) => setDraftValue(event.currentTarget.value)}
          />
          <button type="button" className="dossier-mini-button dossier-mini-button--strong" disabled={!draftValue.trim()} onClick={add}>
            {brainLabel("aliasAdd", lang)}
          </button>
        </li>
      </ul>
    </section>
  );
}

// Dedupe helper: merge another person into this one. The store records the
// redirect; this dossier keeps showing the survivor.
function MergeCard({ dossier, people, brain, onChanged }: {
  dossier: PersonDossier;
  people: PersonSummary[];
  brain: BrainData;
  onChanged: () => void;
}) {
  const { lang } = useLanguage();
  const [target, setTarget] = useState("");
  const others = people.filter((person) => person.id !== dossier.person.id && person.id !== dossier.mergedInto);
  return (
    <section className="dossier-section">
      <h2 className="dossier-section-title">{brainLabel("mergeWith", lang)}</h2>
      <div className="dossier-card dossier-inline-row">
        <Select
          className="dossier-merge-pick"
          aria-label={brainLabel("mergeWith", lang)}
          selectedKey={target}
          onSelectionChange={(key) => setTarget(String(key))}
        >
          <SelectItem id="">{brainLabel("mergeWith", lang)}</SelectItem>
          {others.map((person) => (
            <SelectItem key={person.id} id={person.id} textValue={person.displayName}>{person.displayName}</SelectItem>
          ))}
        </Select>
        <button
          type="button"
          className="dossier-mini-button dossier-mini-button--strong"
          disabled={!target}
          onClick={() => {
            void brain.mergePeople({ fromId: target, toId: dossier.person.id }).then(() => {
              setTarget("");
              onChanged();
            });
          }}
        >
          {brainLabel("mergeAction", lang)}
        </button>
      </div>
    </section>
  );
}

// Openable source citation: hover, keyboard focus, or click reveals the
// popover with date + channel + verbatim quote for every evidence row.
function SourceCite({ evidence }: { evidence: Evidence[] }) {
  const { lang } = useLanguage();
  const [open, setOpen] = useState(false);
  const primary = primaryEvidence(evidence);
  if (!primary) return null;
  return (
    <div
      className="dossier-source"
      onMouseEnter={() => setOpen(true)}
      onMouseLeave={() => setOpen(false)}
    >
      <button
        type="button"
        className="dossier-cite-button"
        aria-expanded={open}
        aria-label={`${brainLabel("showSource", lang)}: ${evidenceCiteLabel(primary, lang)}`}
        onFocus={() => setOpen(true)}
        onBlur={() => setOpen(false)}
        onClick={() => setOpen((current) => !current)}
      >
        {evidenceCiteLabel(primary, lang)}
      </button>
      {open && <EvidencePopover evidence={evidence} />}
    </div>
  );
}

function EvidencePopover({ evidence }: { evidence: Evidence[] }) {
  const { lang } = useLanguage();
  return (
    <div className="dossier-cite-popover" role="group" aria-label={brainLabel("sourceDetail", lang)}>
      {evidence.map((row) => (
        <p key={`${row.citation.eventId}-${row.polarity}`} className="dossier-cite-row" data-polarity={row.polarity}>
          <span className="dossier-cite-quote">{row.quote}</span>
          <span className="dossier-cite-meta">
            <span>{evidenceCiteLabel(row, lang)}</span>
            {row.polarity === "contradicts" && (
              <span data-conflict>{` · ${brainLabel("evidenceContradicts", lang)}`}</span>
            )}
            {row.polarity === "supports" && evidence.length > 1 && (
              <span>{` · ${brainLabel("evidenceSupports", lang)}`}</span>
            )}
          </span>
        </p>
      ))}
    </div>
  );
}
