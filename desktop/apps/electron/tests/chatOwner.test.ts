import { expect, it } from "vitest";
import { chatOwner } from "../src/bundledChat";

it("carries the signed-in email to the chat daemon, and still reads records saved before it was stored", () => {
  const token = "d1.dev-1.signature-dev-1";
  expect(chatOwner(JSON.stringify({ token, owner: { userId: "u", organizationId: "o", email: "me@example.com" } })))
    .toEqual({ userId: "u", organizationId: "o", email: "me@example.com" });
  expect(chatOwner(JSON.stringify({ token, owner: { userId: "u", organizationId: "o" } }))).toEqual({ userId: "u", organizationId: "o" });
  expect(chatOwner(null)).toBeNull();
});
