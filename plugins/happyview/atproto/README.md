# happyview-atproto

Library plugin exposing `happyview.atproto`: AT Protocol identity, DID
document, and service resolution, blob download, label lookup, and
attestation signing. Every export is a thin
translator over one SDK host wrapper; the host does the DID resolution,
network fetch, and signing.

## Lua

```lua
local atproto = require("happyview.atproto")

local pds = atproto.resolve_service_endpoint("did:plc:abc")     -- string or nil
local doc = atproto.resolve_did_doc("alice.example.com")        -- table or nil
local blob = atproto.blob_download("did:plc:abc", "bafy...")    -- {bytes, mime_type, size}
local labels = atproto.get_labels("at://did:plc:abc/app.bsky.feed.post/xyz")
local by_uri = atproto.get_labels_batch({"at://did:plc:a/x/1", "at://did:plc:b/x/2"})

local sig = atproto.sign(record)
local ok = atproto.verify_signature(record, sig, "did:plc:abc")
```

## Surface

- `resolve_service_endpoint(did)` — the AT Protocol service a DID's document
  advertises (its PDS, typically), or nil.
- `resolve_identity(identifier)` — `{did, handle}` for a handle or a DID.
  `handle` is nil unless it was confirmed in both directions.
- `resolve_did_doc(identifier)` — the DID document a handle or a DID resolves
  to, as a table holding the JSON as served: `id`, `alsoKnownAs`,
  `verificationMethod`, `service`, and any other fields. Nil when there is no
  document: a malformed identifier, a handle that does not resolve, a method
  other than `did:plc` or `did:web`, or a document that is missing, invalid,
  or names another DID. It is never cached, so each call reads the current
  document.
- `blob_download(did, cid)` — `{bytes, mime_type, size}`.
- `get_labels(uri)` — labels on one URI, as an array.
- `get_labels_batch(uris)` — labels on a set of URIs, as a table keyed by
  URI; every requested URI is present, possibly with an empty array.
- `sign(record)` — the inline signature object to attach to `record`.
- `verify_signature(record, signature, repo_did)` — boolean.

## Reacting to a new labeler

On `identity:update`, the document is already the new one. Service and key
ids may be relative (`#atproto_labeler`) or carry the DID in front, so match
the end:

```lua
local atproto = require("happyview.atproto")
local log = require("internal.logging")

local function has(entries, fragment)
  for _, entry in ipairs(entries or {}) do
    if entry.id:sub(-#fragment) == fragment then
      return true
    end
  end
  return false
end

function handle(input, ctx)
  local doc = atproto.resolve_did_doc(input.did)
  if doc and has(doc.service, "#atproto_labeler") and has(doc.verificationMethod, "#atproto_label") then
    log.info("account runs a labeler", { did = input.did })
  end
end
```

## Byte convention

`blob_download`'s `bytes` arrives as a Lua string when the blob is valid
UTF-8, and as `{"$bytes": "<base64>"}` otherwise — the form atproto's own
JSON gives bytes, and the same rule an HTTP response body follows. Pass it
on as it is: `happyview.blobs`'s `put` and `happyview.record`'s
`upload_blob` take either form.

## Errors

- `BAD_INPUT` — a missing or malformed argument, or a `get_labels_batch`
  call over 100 URIs; chunk larger batches.
- `RESOLVE_ERROR` — `blob_download` could not resolve the DID, or the PDS it
  resolved to is not a public https host; or `resolve_did_doc` could not get
  an answer, because the PLC directory or `did:web` host rate limited, failed,
  timed out, or was unreachable. Retrying may succeed. Neither
  `resolve_service_endpoint` nor `resolve_did_doc` raises for a DID that has
  no document; both return `nil`.
- `BLOB_ERROR` — the PDS refused the blob fetch.
- `NO_SIGNER` — this instance has no attestation signer configured, from
  `sign` and `verify_signature` alike.
- `HOST_ERROR` — a database or transport failure inside the host.
- `UNVERIFIABLE` — `verify_signature` could not check the signature at all
  (malformed bytes, a missing field, a record that will not encode) and
  raises rather than returning `false`, because only `false` is a statement
  about the record — it means the signature was checked and does not match,
  while an error means no check happened.

## Capabilities

`atproto:read`, `attest:sign`. This library is **High tier**: `attest:sign`
mints a signature asserting this instance vouches for content, and
`atproto:read` reaches any DID's document and service endpoints, any repo's blobs, and any
URI's labels — not just the calling user's own.

Imports exactly `host_atproto_resolve_service`,
`host_atproto_resolve_identity`, `host_atproto_resolve_did_doc`,
`host_atproto_blob_download`, `host_labels_get`, `host_attest_sign`,
`host_attest_verify`.

## Build

```bash
cargo test -p happyview-atproto
cargo build --release --target wasm32-unknown-unknown -p happyview-atproto
```
