import { render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { MeetingPreferences } from "../screens/LocalMeetings";
import type { ChatProvider } from "../data/contract";
import type { LocalMeetings } from "../data/localMeetings";

it("offers only subscription models from a mixed-route provider", async () => {
  const api = { automatic: async () => true, setAutomatic: async (value: boolean) => value,
    model: async () => null, setModel: vi.fn() } as unknown as LocalMeetings;
  const provider: ChatProvider = { id: "codex", name: "Codex", available: true, subscription: true,
    authStatus: "authenticated", accessModes: [], models: [
      { id: "api", name: "GPT · API", reasoningLevels: [], speedTiers: [] },
      { id: "sub", name: "GPT · Subscription", reasoningLevels: [], speedTiers: [] },
    ] };
  render(<MeetingPreferences api={api} providers={async () => [provider]} />);
  expect(await screen.findByRole("option", { name: /GPT · Subscription/ })).toBeTruthy();
  expect(screen.queryByRole("option", { name: /GPT · API/ })).toBeNull();
});
