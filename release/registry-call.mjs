// Calls one registry procedure as the account in HPY_CREDENTIAL (from
// `hpy registry login --export`), the way hpy signs its own requests: the
// access token as a DPoP token, a fresh DPoP proof for the request, and the
// session's client key.
//
//   node release/registry-call.mjs <nsid> '<json input>'
//
// Prints the procedure's answer. Exits 1 on a transport failure, a non-2xx
// status, or an answer carrying `error` (a Lua procedure answers its errors
// with 200 OK). The credential is never printed.

import { createHash, randomBytes, webcrypto } from "node:crypto";

const b64url = (bytes) => Buffer.from(bytes).toString("base64url");

/** The exported credential: base64url of hpy's stored JSON, DPoP key included. */
export function parseCredential(exported) {
  let stored;
  try {
    stored = JSON.parse(Buffer.from(exported.trim(), "base64url").toString("utf8"));
  } catch {
    throw new Error("HPY_CREDENTIAL is not a credential from `hpy registry login --export`");
  }
  const { registry, client_key, access_token, dpop_key } = stored ?? {};
  if (
    typeof registry !== "string" ||
    typeof client_key !== "string" ||
    typeof access_token !== "string" ||
    dpop_key?.kty !== "EC" ||
    dpop_key?.crv !== "P-256" ||
    typeof dpop_key?.d !== "string"
  ) {
    throw new Error("HPY_CREDENTIAL is missing its registry, client key, token or P-256 DPoP key");
  }
  return {
    registry: registry.replace(/\/+$/, ""),
    clientKey: client_key,
    accessToken: access_token,
    jwk: dpop_key,
  };
}

/** A DPoP proof (RFC 9449) for one request, bound to the access token. */
export async function dpopProof(jwk, method, url, accessToken) {
  const key = await webcrypto.subtle.importKey(
    "jwk",
    { kty: "EC", crv: "P-256", x: jwk.x, y: jwk.y, d: jwk.d },
    { name: "ECDSA", namedCurve: "P-256" },
    false,
    ["sign"],
  );
  const header = { alg: "ES256", jwk: { crv: "P-256", kty: "EC", x: jwk.x, y: jwk.y }, typ: "dpop+jwt" };
  const u = new URL(url);
  const claims = {
    ath: b64url(createHash("sha256").update(accessToken).digest()),
    htm: method.toUpperCase(),
    htu: `${u.origin}${u.pathname}`,
    iat: Math.floor(Date.now() / 1000),
    jti: b64url(randomBytes(16)),
  };
  const input = `${b64url(JSON.stringify(header))}.${b64url(JSON.stringify(claims))}`;
  const sig = await webcrypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, key, Buffer.from(input));
  return `${input}.${b64url(new Uint8Array(sig))}`;
}

export async function callProcedure(cred, nsid, input, fetchImpl = fetch) {
  const url = `${cred.registry}/xrpc/${nsid}`;
  const resp = await fetchImpl(url, {
    method: "POST",
    headers: {
      authorization: `DPoP ${cred.accessToken}`,
      dpop: await dpopProof(cred.jwk, "POST", url, cred.accessToken),
      "content-type": "application/json",
      "x-client-key": cred.clientKey,
    },
    body: JSON.stringify(input),
  });
  const text = await resp.text();
  let body;
  try {
    body = JSON.parse(text);
  } catch {
    body = null;
  }
  if (!resp.ok || body === null || (typeof body === "object" && "error" in body)) {
    const why = body && typeof body === "object" ? `${body.error}: ${body.message}` : `HTTP ${resp.status}`;
    throw new Error(`${nsid} failed: ${why}`);
  }
  return body;
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const [nsid, inputJson = "{}"] = process.argv.slice(2);
  try {
    if (!nsid) throw new Error("usage: registry-call.mjs <nsid> '<json input>'");
    const cred = parseCredential(process.env.HPY_CREDENTIAL ?? "");
    const out = await callProcedure(cred, nsid, JSON.parse(inputJson));
    process.stdout.write(`${JSON.stringify(out, null, 2)}\n`);
  } catch (e) {
    process.stderr.write(`${e instanceof Error ? e.message : String(e)}\n`);
    process.exit(1);
  }
}
