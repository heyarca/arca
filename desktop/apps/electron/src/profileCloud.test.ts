import { describe, expect, it } from "vitest";
import { isEditableProfile, profileCloudRequest, profileSaveBody, profileToken, PROFILE_BODY_LIMIT } from "./profileCloud";

const TOKEN = "d1.device0001.a-valid-signature-b64url";
const ORIGIN = "https://arca-the-zone-bio.vercel.app";

const row = {
  displayName: "Jules", headline: "Founder", company: "Arca Labs",
  avatarUrl: "", companyUrl: "https://arca.example", sources: [{ kind: "domain" }],
};

describe("profileToken", () => {
  it("reads the token of a stored sign-in record and refuses everything else", () => {
    expect(profileToken(JSON.stringify({ token: TOKEN, owner: { userId: "u", organizationId: "o" } }))).toBe(TOKEN);
    expect(profileToken(null)).toBeNull();
    expect(profileToken("")).toBeNull();
    expect(profileToken("not json")).toBeNull();
    expect(profileToken(JSON.stringify({ owner: { userId: "u", organizationId: "o" } }))).toBeNull();
    expect(profileToken(JSON.stringify({ token: "bearer-token" }))).toBeNull();
    expect(profileToken(JSON.stringify({ token: 42 }))).toBeNull();
  });
});

/** A recording transport: the request the client actually sent. */
function recordingTransport(reply: () => Response) {
  const sent: { url: string; init?: RequestInit }[] = [];
  const transport: typeof fetch = async (url, init) => {
    sent.push({ url: String(url), init });
    return reply();
  };
  return { transport, sent };
}

describe("profileCloudRequest", () => {
  it("reads the profile with the device header and passes the reply through", async () => {
    const { transport, sent } = recordingTransport(() => Response.json({ profile: row }));
    const result = await profileCloudRequest("read", ORIGIN, TOKEN, null, transport);
    expect(result).toEqual({ kind: "ok", status: 200, body: JSON.stringify({ profile: row }) });
    expect(sent).toHaveLength(1);
    expect(sent[0]!.url).toBe(ORIGIN + "/api/arca/profile");
    expect(sent[0]!.init?.method).toBe("GET");
    expect(new Headers(sent[0]!.init?.headers).get("x-arca-device")).toBe(TOKEN);
  });

  it("saves the whole row with empty fields as null and the pass-through fields intact", async () => {
    const { transport, sent } = recordingTransport(() => Response.json({ profile: row }));
    await profileCloudRequest("save", ORIGIN, TOKEN, {
      displayName: "  Jules ", headline: "   ", company: "Arca Labs",
      avatarUrl: "", companyUrl: "https://kept.example", sources: [{ kind: "domain" }],
    }, transport);
    expect(sent).toHaveLength(1);
    expect(sent[0]!.url).toBe(ORIGIN + "/api/arca/profile");
    expect(sent[0]!.init?.method).toBe("PUT");
    expect(new Headers(sent[0]!.init?.headers).get("content-type")).toBe("application/json");
    expect(new Headers(sent[0]!.init?.headers).get("x-arca-device")).toBe(TOKEN);
    expect(JSON.parse(String(sent[0]!.init?.body))).toEqual({
      displayName: "Jules", headline: null, company: "Arca Labs",
      companyUrl: "https://kept.example", avatarUrl: null, sources: [{ kind: "domain" }],
    });
  });

  it("preserves a long provider avatar and refuses oversized saves before contacting the cloud", async () => {
    const avatarUrl = "https://assets.example/" + "a".repeat(350);
    const { transport, sent } = recordingTransport(() => Response.json({ profile: row }));
    await profileCloudRequest("save", ORIGIN, TOKEN, { ...row, avatarUrl }, transport);
    expect(JSON.parse(String(sent[0]!.init?.body)).avatarUrl).toBe(avatarUrl);
    await expect(profileCloudRequest("save", ORIGIN, TOKEN, { ...row, avatarUrl: "x".repeat(PROFILE_BODY_LIMIT + 1) }, transport)).resolves.toEqual({ kind: "tooLarge" });
    expect(sent).toHaveLength(1);
  });

  it("reports oversized replies instead of handing bytes to the renderer", async () => {
    const { transport } = recordingTransport(() => new Response("x".repeat(PROFILE_BODY_LIMIT + 1)));
    await expect(profileCloudRequest("read", ORIGIN, TOKEN, null, transport)).resolves.toEqual({ kind: "tooLarge" });
  });

  it("throws on origins the sign-in flow would refuse and on invalid save payloads", async () => {
    const { transport, sent } = recordingTransport(() => Response.json(null));
    await expect(profileCloudRequest("read", "http://insecure.example", TOKEN, null, transport)).rejects.toThrow("invalid profile origin");
    await expect(profileCloudRequest("read", "not a url", TOKEN, null, transport)).rejects.toThrow();
    await expect(profileCloudRequest("save", ORIGIN, TOKEN, { displayName: 4 }, transport)).rejects.toThrow("invalid profile");
    await expect(profileCloudRequest("save", ORIGIN, TOKEN, { displayName: "x".repeat(201) }, transport)).rejects.toThrow();
    expect(sent).toEqual([]);
  });
});

describe("profile payload guards", () => {
  it("accepts the shapes the editor sends and carries no surprises", () => {
    expect(isEditableProfile(row)).toBe(true);
    expect(isEditableProfile({ displayName: "", headline: "", company: "", avatarUrl: "", companyUrl: null, sources: [] })).toBe(true);
    expect(isEditableProfile(null)).toBe(false);
    expect(isEditableProfile("row")).toBe(false);
    expect(isEditableProfile({ ...row, companyUrl: "https://x" })).toBe(true);
    expect(isEditableProfile({ ...row, sources: "none" })).toBe(false);
  });

  it("keeps the PUT body within the fields the cloud validates", () => {
    expect(JSON.parse(profileSaveBody(row))).toEqual({
      displayName: "Jules", headline: "Founder", company: "Arca Labs",
      companyUrl: "https://arca.example", avatarUrl: null, sources: [{ kind: "domain" }],
    });
    expect(JSON.parse(profileSaveBody(undefined)).sources).toEqual([]);
    const many = JSON.parse(profileSaveBody({ sources: Array.from({ length: 60 }, () => ({ kind: "domain" })) }));
    expect(many.sources).toHaveLength(60);
  });
});
