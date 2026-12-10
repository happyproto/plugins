// `node --test release/`: calling a registry procedure as the HPY_CREDENTIAL
// account, signed the way hpy signs.

import assert from "node:assert/strict";
import { createHash, webcrypto } from "node:crypto";
import { test } from "node:test";

import { callProcedure, dpopProof, parseCredential } from "./registry-call.mjs";

async function credential() {
  const pair = await webcrypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"]);
  const jwk = await webcrypto.subtle.exportKey("jwk", pair.privateKey);
  const stored = {
    v: 1,
    registry: "https://registry.test/",
    client_key: "ck",
    did: "did:plc:x",
    pds: "https://pds.test",
    scopes: "atproto",
    access_token: "tok",
    dpop_key: jwk,
  };
  return { exported: Buffer.from(JSON.stringify(stored)).toString("base64url"), publicKey: pair.publicKey };
}

const decode = (part) => JSON.parse(Buffer.from(part, "base64url").toString("utf8"));

test("parseCredential reads hpy's export and refuses anything else", async () => {
  const { exported } = await credential();
  const cred = parseCredential(exported);
  assert.equal(cred.registry, "https://registry.test");
  assert.equal(cred.clientKey, "ck");
  assert.equal(cred.accessToken, "tok");
  assert.throws(() => parseCredential("not a credential"), /hpy registry login --export/);
  assert.throws(() => parseCredential(Buffer.from("{}").toString("base64url")), /missing/);
});

test("dpopProof is an ES256 proof bound to the method, url and token, signed by the key", async () => {
  const { exported, publicKey } = await credential();
  const cred = parseCredential(exported);
  const proof = await dpopProof(cred.jwk, "post", "https://registry.test/xrpc/a.b.c?x=1", "tok");
  const [h, c, s] = proof.split(".");
  const header = decode(h);
  const claims = decode(c);
  assert.equal(header.typ, "dpop+jwt");
  assert.equal(header.alg, "ES256");
  assert.equal(header.jwk.d, undefined, "the private key never goes in the header");
  assert.equal(claims.htm, "POST");
  assert.equal(claims.htu, "https://registry.test/xrpc/a.b.c");
  assert.equal(claims.ath, createHash("sha256").update("tok").digest("base64url"));
  const ok = await webcrypto.subtle.verify(
    { name: "ECDSA", hash: "SHA-256" },
    publicKey,
    Buffer.from(s, "base64url"),
    Buffer.from(`${h}.${c}`),
  );
  assert.ok(ok);
});

test("callProcedure posts the input with the DPoP token, proof and client key", async () => {
  const cred = parseCredential((await credential()).exported);
  let seen;
  const fake = async (url, init) => {
    seen = { url, init };
    return new Response(JSON.stringify({ dryRun: true }), { status: 200 });
  };
  const out = await callProcedure(cred, "at.happyproto.registry.repairReleaseRecords", { dryRun: true }, fake);
  assert.deepEqual(out, { dryRun: true });
  assert.equal(seen.url, "https://registry.test/xrpc/at.happyproto.registry.repairReleaseRecords");
  assert.equal(seen.init.method, "POST");
  assert.equal(seen.init.headers.authorization, "DPoP tok");
  assert.equal(seen.init.headers["x-client-key"], "ck");
  assert.ok(seen.init.headers.dpop.split(".").length === 3);
  assert.deepEqual(JSON.parse(seen.init.body), { dryRun: true });
});

test("callProcedure fails on an error answer, even with 200 OK, and on a bad status", async () => {
  const cred = parseCredential((await credential()).exported);
  const answer = (status, body) => async () => new Response(body, { status });
  await assert.rejects(
    callProcedure(cred, "a.b.c", {}, answer(200, JSON.stringify({ error: "Forbidden", message: "no" }))),
    /Forbidden: no/,
  );
  await assert.rejects(callProcedure(cred, "a.b.c", {}, answer(502, "bad gateway")), /HTTP 502/);
});
