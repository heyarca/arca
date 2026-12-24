// Only these fixed strings are ever visible on the lock screen.
export function notification(kind, host, thread, account) {
  const title = { finished: "Arca · Run finished", approval: "Arca · Approval needed" }[kind];
  if (!title) throw new Error("Unknown notification");
  return { aps: { alert: { title }, sound: "default" }, host, thread, account };
}

const encode = bytes => btoa(String.fromCharCode(...bytes)).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
const segment = obj => encode(new TextEncoder().encode(JSON.stringify(obj)));
let cached;

async function providerToken(env) {
  const now = Math.floor(Date.now() / 1000);
  if (cached && cached.key === env.APNS_KEY_ID && cached.until > now) return cached.jwt;
  const raw = atob(env.APNS_PRIVATE_KEY.replace(/-----[^-]+-----|\s/g, ""));
  const key = await crypto.subtle.importKey("pkcs8", Uint8Array.from(raw, c => c.charCodeAt(0)),
    { name: "ECDSA", namedCurve: "P-256" }, false, ["sign"]);
  const input = segment({ alg: "ES256", kid: env.APNS_KEY_ID }) + "." + segment({ iss: env.APNS_TEAM_ID, iat: now });
  const signature = await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, key, new TextEncoder().encode(input));
  const jwt = input + "." + encode(new Uint8Array(signature));
  cached = { jwt, until: now + 3000, key: env.APNS_KEY_ID };
  return jwt;
}

export async function deliver(env, device, payload, eventId) {
  if (!env.APNS_PRIVATE_KEY || !env.APNS_KEY_ID || !env.APNS_TEAM_ID) return { retry: true };
  if (payload.kind === "promise") {
    const title = device.lang === "ko" ? "Arca · 챙길 약속이 있어요" : "Arca · Something you promised is due";
    payload = { aps: { alert: { title }, sound: "default" }, kind: "promise", account: device.account };
  }
  const origin = device.sandbox ? "https://api.sandbox.push.apple.com" : "https://api.push.apple.com";
  const response = await fetch(origin + "/3/device/" + device.token, {
    method: "POST", redirect: "manual", headers: {
      authorization: "bearer " + await providerToken(env), "apns-topic": env.APNS_TOPIC,
      "apns-id": eventId, "apns-push-type": "alert", "apns-priority": "10",
      "apns-expiration": String(Math.floor(Date.now() / 1000) + 900)
    }, body: JSON.stringify(payload)
  });
  if (response.status === 200) {
    const accepted = response.headers.get("apns-id");
    // A live Wrangler tail can verify delivery to Apple without recording device or chat data.
    console.info("APNs HTTP 200", accepted);
    return { accepted };
  }
  const error = await response.json().catch(() => ({}));
  if (response.status === 410 || error.reason === "BadDeviceToken" || error.reason === "DeviceTokenNotForTopic") {
    return { invalid: true, timestamp: error.timestamp };
  }
  return { retry: response.status === 403 || response.status === 429 || response.status >= 500 };
}
