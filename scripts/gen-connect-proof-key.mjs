#!/usr/bin/env node
// Prints a new ES256 key pair for the ARCA Connect account proof
// (docs/ARCA-PEOPLE.md §3). Writes nothing to disk.
//
//   node scripts/gen-connect-proof-key.mjs
//
// stdout line 1 -> ARCA_CONNECT_PROOF_KEY on the ARCA server (secret).
// stdout line 2 -> ARCA_PROOF_KEYS on the relay (public; append to rotate).

import { randomBytes } from "node:crypto";

import { exportJWK, generateKeyPair } from "jose";

const kid = randomBytes(9).toString("base64url");
const { publicKey, privateKey } = await generateKeyPair("ES256", { extractable: true });
const { kty, crv, x, y, d } = await exportJWK(privateKey);
const pub = await exportJWK(publicKey);

// Labels go to stderr so `2>/dev/null` leaves exactly the two values.
console.error("ARCA_CONNECT_PROOF_KEY (ARCA server, secret):");
console.log(JSON.stringify({ kty, crv, x, y, d, kid }));
console.error("ARCA_PROOF_KEYS (relay, public):");
console.log(JSON.stringify([{ kty: pub.kty, crv: pub.crv, x: pub.x, y: pub.y, kid }]));
