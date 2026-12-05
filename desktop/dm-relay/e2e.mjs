// Client-side end-to-end encryption plan, as working code (WebCrypto only, no dependency).
// Each account makes an ECDH P-256 key pair once per device; the public half is published to the
// relay's KeyBox. Two people derive the same AES-256-GCM key from their own private key and the
// other's public key. The relay only ever holds `envelope` (ciphertext) and `nonce`.
// ponytail: one static key pair per account, no forward secrecy or per-device keys; upgrade to a
// double ratchet (or MLS) before handling anything sensitive. Safety numbers (key fingerprints) are
// not shown yet, so a malicious relay could swap a published key: show them in the trainer card first.

const subtle = globalThis.crypto.subtle;
const toB64 = (bytes) => Buffer.from(bytes).toString("base64");
const fromB64 = (text) => new Uint8Array(Buffer.from(text, "base64"));

export async function makeIdentity() {
  const pair = await subtle.generateKey({ name: "ECDH", namedCurve: "P-256" }, true, ["deriveKey"]);
  return { privateKey: pair.privateKey, publicKey: toB64(await subtle.exportKey("raw", pair.publicKey)) };
}

async function sharedKey(privateKey, peerPublicKey) {
  const peer = await subtle.importKey("raw", fromB64(peerPublicKey), { name: "ECDH", namedCurve: "P-256" }, false, []);
  return subtle.deriveKey({ name: "ECDH", public: peer }, privateKey, { name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
}

/** The message object ({text} or {card}) as ciphertext the relay can store. `aad` binds it to the conversation and sender. */
export async function seal(privateKey, peerPublicKey, message, aad) {
  const nonce = crypto.getRandomValues(new Uint8Array(12));
  const body = new TextEncoder().encode(JSON.stringify(message));
  const sealed = await subtle.encrypt({ name: "AES-GCM", iv: nonce, additionalData: new TextEncoder().encode(aad) }, await sharedKey(privateKey, peerPublicKey), body);
  return { envelope: toB64(new Uint8Array(sealed)), nonce: toB64(nonce) };
}

export async function open(privateKey, peerPublicKey, stored, aad) {
  const plain = await subtle.decrypt({ name: "AES-GCM", iv: fromB64(stored.nonce), additionalData: new TextEncoder().encode(aad) }, await sharedKey(privateKey, peerPublicKey), fromB64(stored.envelope));
  return JSON.parse(new TextDecoder().decode(plain));
}
