import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { ReactNode } from "react";
import { ChatFactCard } from "../components/ChatFactCard";
import { DossierDrawerHost, useDossierDrawer } from "../components/DossierDrawer";
import { PersonToken } from "../components/PersonToken";
import {
  ALIAS_KIND_LABELS,
  BRAIN_LABELS,
  CHANNEL_LABELS,
  ENTITY_KIND_LABELS,
  PREDICATE_LABELS,
  PROMISE_STATE_LABELS,
  REACTION_LABELS,
  STATUS_LABELS,
  createSyntheticBrain,
} from "../data/brain";
import type { BrainData, BrainLabelKey, Fact, PersonChange } from "../data/brain";
import { Dossier } from "../screens/Dossier";
import { PeopleList } from "../screens/PeopleList";

const en = (key: BrainLabelKey) => BRAIN_LABELS[key].en;

function renderDossier(personId: string, brain: BrainData = createSyntheticBrain()) {
  return render(<Dossier brain={brain} personId={personId} onBack={() => {}} />);
}

describe("Dossier", () => {
  it("renders the dossier sections in the relationship reading order", async () => {
    renderDossier("person-hana");
    await screen.findByRole("heading", { name: "Hana Kim" });
    const titles = screen.getAllByRole("heading", { level: 2 }).map((heading) => heading.textContent);
    expect(titles).toEqual([
      en("sectionTasks"),
      en("sectionConversations"),
      en("sectionPromises"),
      en("sectionChanges"),
      en("sectionLinks"),
      en("aliasesSection"),
      en("mergeWith"),
    ]);
  });

  it("shows validity and learned times on fact cards", async () => {
    renderDossier("person-hana");
    await screen.findByRole("heading", { name: "Hana Kim" });
    expect(screen.getAllByText(/^Valid: /)).toHaveLength(4);
    expect(screen.getAllByText(/^Learned: /)).toHaveLength(4);
    // One card pins the knowledge axis separately from the effectivity axis:
    // validity "Sep 1, 2026 – present" vs. learned "Nov 10, 2026".
    expect(screen.getByText("Valid: Sep 1, 2026 – present")).toBeTruthy();
    expect(screen.getByText("Learned: Nov 10, 2026")).toBeTruthy();
  });

  it("opens a source popover with date, channel, and quote on keyboard focus", async () => {
    renderDossier("person-hana");
    await screen.findByRole("heading", { name: "Hana Kim" });
    const tasks = screen.getByRole("heading", { name: en("sectionTasks") }).closest("section") as HTMLElement;
    const cite = within(tasks).getAllByRole("button", { name: /Show source/ })[0] as HTMLElement;
    fireEvent.focus(cite);
    const popover = within(tasks).getByRole("group", { name: en("sourceDetail") });
    expect(popover.textContent).toContain("the estimate should arrive by Friday");
    expect(popover.textContent).toContain("Meeting");
    expect(popover.textContent).toContain("2026");
    fireEvent.blur(cite);
    await waitFor(() => expect(within(tasks).queryByRole("group", { name: en("sourceDetail") })).toBeNull());
  });

  it("flags conflicting facts and exposes both sources", async () => {
    renderDossier("person-hana");
    await screen.findByRole("heading", { name: "Hana Kim" });
    expect(screen.getByText(en("needsConfirmation"))).toBeTruthy();
    const card = screen.getByText(en("needsConfirmation")).closest("li") as HTMLElement;
    fireEvent.focus(within(card).getByRole("button", { name: /Show source/ }));
    const popover = within(card).getByRole("group", { name: en("sourceDetail") });
    expect(popover.textContent).toContain("moved to Example Studio");
    expect(popover.textContent).toContain("still describing herself as independent");
    expect(popover.textContent).toContain(en("evidenceContradicts"));
  });

  it("renders the empty state with the add-from-meeting CTA", async () => {
    const onAdd = vi.fn();
    render(<Dossier brain={createSyntheticBrain()} personId="person-sora" onBack={() => {}} onAddFromMeeting={onAdd} />);
    expect(await screen.findByRole("heading", { name: en("emptyTitle") })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: en("addFromMeeting") }));
    expect(onAdd).toHaveBeenCalledOnce();
  });

  it("keeps the add-from-meeting CTA disabled without a handler", async () => {
    render(<Dossier brain={createSyntheticBrain()} personId="person-ghost" onBack={() => {}} />);
    const cta = await screen.findByRole("button", { name: en("addFromMeeting") });
    expect(cta).toHaveProperty("disabled", true);
  });

  it("goes back to the person list", async () => {
    const onBack = vi.fn();
    render(<Dossier brain={createSyntheticBrain()} personId="person-hana" onBack={onBack} />);
    fireEvent.click(await screen.findByRole("button", { name: en("back") }));
    expect(onBack).toHaveBeenCalledOnce();
  });

  it("separates promise directions and marks overdue deadlines", async () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date("2026-11-30T12:00:00Z"));
    renderDossier("person-hana");
    await screen.findByRole("heading", { name: "Hana Kim" });
    const promises = screen.getByRole("heading", { name: en("sectionPromises") }).closest("section") as HTMLElement;
    expect(within(promises).getAllByText(en("owedByMe")).length).toBeGreaterThan(0);
    expect(within(promises).getAllByText(en("owedToMe")).length).toBeGreaterThan(0);
    const row = (action: string) => within(within(promises).getByText(action).closest("li")!);
    expect(row("Feedback on the pilot brief").getByText(en("overdue"))).toBeTruthy();
    expect(row("Send the pilot estimate").queryByText(en("overdue"))).toBeNull();
    expect(within(promises).getByText(en("promiseDone"))).toBeTruthy();
  });

  it("renames a person and keeps the old name as an alias", async () => {
    const brain = createSyntheticBrain();
    renderDossier("person-hana", brain);
    await screen.findByRole("heading", { name: "Hana Kim" });
    fireEvent.click(screen.getByRole("button", { name: en("editName") }));
    const field = screen.getByRole("textbox", { name: en("editName") });
    fireEvent.change(field, { target: { value: "Hana Park" } });
    fireEvent.click(screen.getByRole("button", { name: en("save") }));
    expect(await screen.findByRole("heading", { name: "Hana Park" })).toBeTruthy();
    expect(screen.getByText("Hana Kim")).toBeTruthy();
    const people = await brain.listPeople();
    expect(people.map((person) => person.displayName)).toEqual(["Hana Park", "Minho Choi", "Sora Han"]);
  });

  it("edits a profile field as a new bi-temporal claim version", async () => {
    const brain = createSyntheticBrain();
    renderDossier("person-hana", brain);
    await screen.findByRole("heading", { name: "Hana Kim" });
    fireEvent.click(screen.getByRole("button", { name: `Edit: Telegram in the evening` }));
    fireEvent.change(screen.getByRole("textbox", { name: "Contact preference" }), { target: { value: "Telegram after 19:00" } });
    fireEvent.change(screen.getByLabelText(en("effectiveFrom")), { target: { value: "2026-12-01" } });
    fireEvent.click(screen.getByRole("button", { name: en("save") }));
    // The new version is both the open identity claim and a history row.
    expect((await screen.findAllByText("Telegram after 19:00")).length).toBe(2);
    const edited = screen.getAllByText(en("edited"));
    expect(edited).toHaveLength(2);
    for (const badge of edited) {
      expect(badge.getAttribute("title")).toBe(`Previous value: Telegram in the evening`);
    }
    expect(screen.getByText("Telegram in the evening")).toBeTruthy();
    const oldCard = screen.getByText("Telegram in the evening").closest("li") as HTMLElement;
    expect(within(oldCard).getByText(/^Valid: Apr 10, 2026 – Dec 1, 2026$/)).toBeTruthy();
  });

  it("adds and deletes aliases", async () => {
    const brain = createSyntheticBrain();
    renderDossier("person-hana", brain);
    await screen.findByRole("heading", { name: "Hana Kim" });
    fireEvent.change(screen.getByRole("combobox", { name: en("aliasesSection") }), { target: { value: "handle" } });
    fireEvent.change(screen.getByRole("textbox", { name: en("aliasValue") }), { target: { value: "@hana-b" } });
    fireEvent.click(screen.getByRole("button", { name: en("aliasAdd") }));
    expect(await screen.findByText("@hana-b")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: `Delete alias: @hana-example` }));
    await waitFor(() => expect(screen.queryByText("@hana-example")).toBeNull());
    const dossier = await brain.getPersonDossier("person-hana");
    expect(dossier?.aliases.map((alias) => alias.value)).toEqual(["Hana K.", "@hana-b"]);
  });

  it("merges another person into this dossier", async () => {
    const brain = createSyntheticBrain();
    renderDossier("person-hana", brain);
    await screen.findByRole("heading", { name: "Hana Kim" });
    const mergeSelect = screen.getByRole("combobox", { name: en("mergeWith") });
    // The merge targets load after the dossier is ready.
    await waitFor(() => expect(within(mergeSelect).getByRole("option", { name: "Minho Choi" })).toBeTruthy());
    fireEvent.change(mergeSelect, { target: { value: "person-minho" } });
    fireEvent.click(screen.getByRole("button", { name: en("mergeAction") }));
    await waitFor(async () => {
      const people = await brain.listPeople();
      expect(people.map((person) => person.id)).toEqual(["person-hana", "person-sora"]);
    });
    const merged = await brain.getPersonDossier("person-minho");
    expect(merged?.mergedInto).toBe("person-hana");
    const survivor = await brain.getPersonDossier("person-hana");
    expect(survivor?.aliases.some((alias) => alias.value === "@minho-example")).toBe(true);
  });
});

describe("Dossier drawer", () => {
  it("opens from a person token while the host content stays visible", async () => {
    render(
      <DossierDrawerHost brain={createSyntheticBrain()}>
        <article>Transcript mentions <PersonToken personId="person-hana" name="Hana Kim" /> twice.</article>
      </DossierDrawerHost>,
    );
    expect(screen.getByText(/Transcript mentions/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Hana Kim" }));
    const drawer = await screen.findByRole("dialog", { name: en("drawerLabel") });
    expect(within(drawer).getByRole("heading", { name: "Hana Kim" })).toBeTruthy();
    expect(screen.getByText(/Transcript mentions/)).toBeTruthy();
    fireEvent.keyDown(document, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("closes with the close button and renders tokens as text without a host", async () => {
    function HostlessFixture(): ReactNode {
      return <p>No host here: <PersonToken personId="person-hana" name="Hana Kim" />.</p>;
    }
    const { rerender } = render(<HostlessFixture />);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.queryByRole("button", { name: "Hana Kim" })).toBeNull();
    rerender(
      <DossierDrawerHost brain={createSyntheticBrain()}>
        <HostlessFixture />
      </DossierDrawerHost>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Hana Kim" }));
    fireEvent.click(await screen.findByRole("button", { name: en("drawerClose") }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("opens the same drawer from the people list", async () => {
    const brain = createSyntheticBrain();
    function ListHarness(): ReactNode {
      const drawer = useDossierDrawer();
      return <PeopleList brain={brain} onSelect={(personId) => drawer?.open(personId)} />;
    }
    render(
      <DossierDrawerHost brain={brain}>
        <ListHarness />
      </DossierDrawerHost>,
    );
    fireEvent.click(await screen.findByRole("button", { name: /Hana Kim/ }));
    const drawer = await screen.findByRole("dialog", { name: en("drawerLabel") });
    expect(within(drawer).getByRole("heading", { name: "Hana Kim" })).toBeTruthy();
  });
});

describe("Live AI-driven dossier updates", () => {
  it("pushes AI-committed claims into the open drawer live and flags the row fresh", async () => {
    const brain = createSyntheticBrain();
    render(
      <DossierDrawerHost brain={brain}>
        <article>Meeting note mentions <PersonToken personId="person-minho" name="Minho Choi" />.</article>
      </DossierDrawerHost>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Minho Choi" }));
    await screen.findByRole("heading", { name: "Minho Choi" });

    await brain.addClaim({
      subjectId: "person-minho", predicate: "role", value: "CTO at Acme",
      validFrom: "2026-11-30T00:00:00Z", source: "ai",
    });

    // Both projections of the new version (identity strip + changed info).
    const values = await screen.findAllByText("CTO at Acme");
    expect(values).toHaveLength(2);
    for (const value of values) {
      const row = value.closest("li") as HTMLElement;
      expect(row.getAttribute("data-fresh")).toBe("true");
      expect(within(row).getByText(en("aiBadge")).getAttribute("title")).toBe(en("aiDerived"));
    }
    expect(within(values[0]!.closest("li") as HTMLElement).getByTitle(en("aiDerived")).textContent).toBe(en("aiBadge"));

    // The fresh marker fades out on its own (~2.8s), without any reload.
    await waitFor(() => expect(screen.getAllByText("CTO at Acme")[0]!.closest("li")?.getAttribute("data-fresh")).toBeNull(), { timeout: 4500 });
  });

  it("announces AI-committed promises with direction and freshness", async () => {
    const brain = createSyntheticBrain();
    render(
      <DossierDrawerHost brain={brain}>
        <PersonToken personId="person-hana" name="Hana Kim" />
      </DossierDrawerHost>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Hana Kim" }));
    await screen.findByRole("heading", { name: "Hana Kim" });

    await brain.addPromise({ promisorId: "person-hana", beneficiaryId: "person-sora", action: "Share the print vendor contact" });

    const row = (await screen.findByText("Share the print vendor contact")).closest("li") as HTMLElement;
    expect(row.getAttribute("data-fresh")).toBe("true");
    expect(within(row).getByText(en("owedByMe"))).toBeTruthy();
  });

  it("notifies subscribers for committed signals and stops after unsubscribe", async () => {
    const brain = createSyntheticBrain();
    const seen: PersonChange[] = [];
    const unsubscribe = brain.subscribePerson("person-hana", (change) => seen.push(change));
    await brain.addSignal({ personId: "person-hana", kind: "give", occurredAt: "2026-11-30T08:00:00Z", weight: 2 });
    await brain.addClaim({ subjectId: "person-hana", predicate: "role", value: "Head of design", validFrom: "2026-11-30T00:00:00Z", source: "ai" });
    expect(seen.map((change) => change.kind)).toEqual(["signal", "fact"]);
    unsubscribe();
    await brain.addSignal({ personId: "person-hana", kind: "take", occurredAt: "2026-11-30T08:30:00Z" });
    expect(seen).toHaveLength(2);
    expect(brain.unsubscribePerson).toBeTypeOf("function");
  });
});

describe("Chat fact card", () => {
  const aiFact: Fact = {
    id: "claim-ai-1", slotKey: "person-minho+role", predicate: "role", value: "CTO at Acme", objectEntityId: null,
    validFrom: "2026-11-30T00:00:00Z", validTo: null, learnedFrom: "2026-11-30T10:00:00Z", learnedTo: null,
    confidence: 0.8, evidence: [], supersedesValue: "Engineering manager", source: "ai",
  };

  it("renders the committed fact with the AI badge and source, and undoes it", async () => {
    const brain = createSyntheticBrain();
    render(
      <DossierDrawerHost brain={brain}>
        <article>Chat transcript</article>
        <ChatFactCard brain={brain} fact={aiFact} personId="person-minho" personName="Minho Choi" />
      </DossierDrawerHost>,
    );
    expect(screen.getByText(/role updated to CTO at Acme/i)).toBeTruthy();
    expect(within(screen.getByRole("status")).getByTitle(en("aiDerived"))).toBeTruthy();
    expect(screen.getByText(`${en("factSource")} ${en("sourceThisConversation")}`)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: en("undo") }));
    expect(await screen.findByText(en("undone"))).toBeTruthy();
    const dossier = await brain.getPersonDossier("person-minho");
    expect(dossier?.changes.find((row) => row.id === aiFact.id)?.validTo).not.toBeNull();
  });

  it("opens the dossier drawer from the card's person token", async () => {
    const brain = createSyntheticBrain();
    render(
      <DossierDrawerHost brain={brain}>
        <article>Chat transcript</article>
        <ChatFactCard brain={brain} fact={aiFact} personId="person-minho" personName="Minho Choi" />
      </DossierDrawerHost>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Minho Choi" }));
    const drawer = await screen.findByRole("dialog", { name: en("drawerLabel") });
    expect(within(drawer).getByRole("heading", { name: "Minho Choi" })).toBeTruthy();
  });
});

it("never uses owner wording in any product copy", () => {
  const labelMaps = [
    BRAIN_LABELS, CHANNEL_LABELS, PREDICATE_LABELS, ENTITY_KIND_LABELS,
    ALIAS_KIND_LABELS, STATUS_LABELS, PROMISE_STATE_LABELS, REACTION_LABELS,
  ] as const;
  for (const map of labelMaps) {
    for (const bilingual of Object.values(map)) {
      for (const text of Object.values(bilingual)) {
        expect(text.toLowerCase()).not.toContain("owner");
        expect(text).not.toContain("오너");
      }
    }
  }
});
