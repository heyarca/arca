import { useEffect, useState } from "react";
import { SearchField } from "../components/SearchField";
import { brainLabel, formatDay, openPromisesLabel } from "../data/brain";
import type { BrainData, PersonSummary } from "../data/brain";
import { useLanguage } from "../strings/language";
import "../styles/dossier.css";

// List of everyone the brain knows, with name search. Selecting a person
// opens their dossier; production wiring mounts this beside <Dossier/>.
export function PeopleList({ brain, selectedId, onSelect }: {
  brain: BrainData;
  selectedId?: string | null;
  onSelect: (personId: string) => void;
}) {
  const { lang } = useLanguage();
  const [query, setQuery] = useState("");
  const [people, setPeople] = useState<PersonSummary[] | "error" | null>(null);
  const [retryCount, setRetryCount] = useState(0);

  useEffect(() => {
    let current = true;
    brain.listPeople(query).then(
      (value) => { if (current) setPeople(value); },
      () => { if (current) setPeople("error"); },
    );
    return () => { current = false; };
  }, [brain, query, retryCount]);

  return (
    <div className="dossier-people">
      <header className="dossier-people-header">
        <h1>{brainLabel("peopleTitle", lang)}</h1>
      </header>
      <SearchField
        wrapperClassName="dossier-people-search"
        aria-label={brainLabel("searchPeople", lang)}
        placeholder={brainLabel("searchPeople", lang)}
        value={query}
        onChange={(event) => setQuery(event.currentTarget.value)}
      />
      {people === null ? (
        <p className="dossier-people-note" role="status">{brainLabel("loading", lang)}</p>
      ) : people === "error" ? (
        <div className="dossier-people-note" role="alert">
          <p>{brainLabel("loadError", lang)}</p>
          <button type="button" className="dossier-retry" onClick={() => setRetryCount((count) => count + 1)}>
            {brainLabel("retry", lang)}
          </button>
        </div>
      ) : people.length === 0 ? (
        <p className="dossier-people-note">{brainLabel(query ? "noPeopleMatch" : "noPeople", lang)}</p>
      ) : (
        <ul className="dossier-people-list">
          {people.map((person) => (
            <li key={person.id}>
              <button
                type="button"
                className="dossier-person-row"
                aria-current={selectedId === person.id || undefined}
                onClick={() => onSelect(person.id)}
              >
                <span className="dossier-person-avatar" aria-hidden="true">
                  {person.displayName.trim().charAt(0).toUpperCase()}
                </span>
                <span className="dossier-person-main">
                  <span className="dossier-person-name">{person.displayName}</span>
                  {person.affiliation && <span className="dossier-person-affiliation">{person.affiliation}</span>}
                </span>
                <span className="dossier-person-meta">
                  {person.openPromises > 0 && <span className="dossier-person-open">{openPromisesLabel(person.openPromises, lang)}</span>}
                  {person.lastContactAt && (
                    <span>{`${brainLabel("lastContact", lang)} · ${formatDay(person.lastContactAt, lang)}`}</span>
                  )}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
