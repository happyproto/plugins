// A handler written against the generated declarations. The check fails if
// they do not type-check, or if any line marked `@ts-expect-error` stops
// being an error, which is how a wrong type that still compiles is caught.
import type { Params, Output } from "happyview:lexicons/com.example.feed.getPosts";
import type { Record as Post, Event } from "happyview:lexicons/com.example.feed.post";
import type { Output as Listed } from "happyview:lexicons/com.example.feed.listRecords";
import type { QueryCtx, JobCtx, RecordEvent } from "happyview:ctx";
import * as db from "happyview.db";
import * as record from "happyview.record";
import * as spaces from "happyview.spaces";
import * as http from "happyview.http";
import log from "internal.logging";
import time from "internal.time";
import tids from "internal.tids";
import json from "internal.json";
import cache, { invalidate } from "internal.cache";

export default async function handle(input: Params, ctx: QueryCtx): Promise<Output> {
  const actor: string = input.actor;
  const limit: number | undefined = input.limit;
  // @ts-expect-error params has no such field
  input.nope;
  const caller: string | undefined = ctx.caller_did;
  const env: string | undefined = ctx.env["API"];

  const response = await http.get("https://example.com", { headers: {} });
  const status: number = response.status;

  const page = await db.records("com.example.feed.post")
    .where("text", "like", "%hello%")
    .sort("createdAt", "asc")
    .limit(input.limit)
    .run();
  const first: string | undefined = page.records[0]?.uri;
  const cursor: string | null | undefined = page.cursor;
  // @ts-expect-error where() takes only the listed operators
  db.records("x").where("text", "~", "a");
  const one = await db.get("at://did:plc:x/com.example.feed.post/1");
  const body = one?.record;
  const written = await record.create("com.example.feed.post", { text: "hi" }, { rkey: "1" });
  const uri: string = written.uri;
  const space = await spaces.info("at://did:plc:x/space/com.example/a");
  const members = space ? await spaces.get(space.uri).members() : [];
  const doc = `${first} ${cursor} ${String(body)} ${uri} ${members.length}`;

  const post: Post = {
    text: `${actor} ${limit} ${caller} ${env} ${status} ${doc}`,
    createdAt: "2026-10-24T00:00:00Z",
    kind: "anything else",
    visibility: "public",
  };
  // @ts-expect-error a closed enum refuses other values
  const bad: Post = { text: "", createdAt: "", visibility: "secret" };
  void bad;
  return { posts: [post] };
}

export async function job(_input: unknown, ctx: JobCtx): Promise<void> {
  ctx.job.progress({ done: 1 });
  if (ctx.job.should_stop()) return;
  await ctx.job.wait(5);
}

export function onPost(event: Event): string | undefined {
  const generic: RecordEvent = event;
  void generic;
  return event.record?.text;
}

// A lexicon `unknown` is an index-signature object, so a library's records
// and another lexicon's record have to fit it as they are.
export async function listRecords(): Promise<Listed> {
  const page = await db.records("com.example.feed.post").run();
  const post: Post = { text: "", createdAt: "" };
  // @ts-expect-error an `unknown` is an object, not a string
  const bad: Listed = { records: ["text"] };
  void bad;
  return { records: [...page.records, post] };
}

// The built-ins answer at once, through the default export or by name.
export function builtins(): string {
  log.info("built-ins", { at: time.now() });
  const parsed: number | null = time.from_iso8601("2026-10-24T00:00:00Z");
  // @ts-expect-error from_iso8601 can answer null
  const ms: number = time.from_iso8601("nope");
  void ms;
  const rkey: string = tids.create();
  const at: number = tids.from_tid(tids.to_tid(parsed ?? 0));
  const job: string = cache.refresh("com.example.feed.getPosts", { actor: "did:plc:x" }).job_id;
  const removed: number = invalidate("com.example.feed.getPosts").removed;
  return json.encode({ rkey, at: time.to_iso8601(at), job, removed, back: json.decode("{}") });
}
