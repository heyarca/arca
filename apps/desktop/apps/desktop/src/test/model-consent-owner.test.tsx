import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { ModelPicker, rememberMeteredChoice } from "../components/ModelPicker";
import type { ChatProvider, ChatSelection } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const KEY = "arcaThreadModel:new";
const metered: ChatProvider = {
  id: "codex", driver: "codex", name: "codex", available: true, state: "ready", authStatus: "authenticated", subscription: false,
  models: [{ id: "codex-m", name: "codex model", reasoningLevels: [], speedTiers: [] }], accessModes: ["full-access"], defaultMode: "full-access",
};
const allowed = { provider: "codex", model: "codex-m", allowMetered: true };

/** The picker as one owner sees it; `seen` collects what each turn would run on. */
async function open(owner: string, threadId: string | null = null) {
  cleanup();
  const seen: (ChatSelection | undefined)[] = [];
  render(<LanguageProvider><ModelPicker owner={owner} data={fixtureData({ listChatProviders: async () => [metered] })}
    threadId={threadId} open onOpenChange={() => {}} onSelection={(selection) => seen.push(selection)} /></LanguageProvider>);
  // The row in the list; the picker's own button also names the model once one is chosen.
  const row = await screen.findByRole("button", { name: new RegExp(`^codex model.*${labels.modelBillingMeteredShort}`, "i") });
  return { seen, row };
}

describe("a usage-billed route is allowed per owner", () => {
  it("does not carry one owner's permission to another owner on the same Mac", async () => {
    const first = await open("org:first");
    expect(first.seen.at(-1)).toBeUndefined();
    fireEvent.click(first.row);
    await waitFor(() => expect(first.seen.at(-1)).toMatchObject(allowed));

    const second = await open("org:second");
    expect(second.seen.some((selection) => selection?.allowMetered)).toBe(false);
    expect(second.seen.at(-1)).toBeUndefined();

    // The first owner's permission is still theirs.
    const again = await open("org:first");
    await waitFor(() => expect(again.seen.at(-1)).toMatchObject(allowed));
  });

  it("never tells the next owner's daemon what the owner before them picked", async () => {
    rememberMeteredChoice("t1", allowed, "org:first");
    const told: string[] = [];
    const data = fixtureData({ listChatProviders: async () => [metered] });
    const picker = (owner: string) => <LanguageProvider><ModelPicker owner={owner} data={data} threadId="t1" open={false}
      onOpenChange={() => {}} onPicked={(pick) => told.push(`${owner} ${pick.model}`)} /></LanguageProvider>;
    const { rerender } = render(picker("org:first"));
    await waitFor(() => expect(told).toEqual(["org:first codex-m"]));
    rerender(picker("org:second"));
    await screen.findByRole("button", { name: `${labels.modelPicker}: ${labels.modelPickerNone}` });
    expect(told).toEqual(["org:first codex-m"]);
  });

  it("asks again when a saved permission names no owner", async () => {
    localStorage.setItem(KEY, JSON.stringify(allowed));
    const { seen, row } = await open("org:first");
    expect(seen.some((selection) => selection?.allowMetered)).toBe(false);
    fireEvent.click(row);
    await waitFor(() => expect(seen.at(-1)).toMatchObject(allowed));
    expect(JSON.parse(localStorage.getItem(KEY) ?? "null")).toMatchObject({ ...allowed, allowedBy: "org:first" });
  });

  it("keeps a thread's permission with the owner who sent its first message", async () => {
    rememberMeteredChoice("t1", allowed, "org:first");
    const other = await open("org:second", "t1");
    expect(other.seen.some((selection) => selection?.allowMetered)).toBe(false);
    const owner = await open("org:first", "t1");
    await waitFor(() => expect(owner.seen.at(-1)).toMatchObject(allowed));
  });
});
