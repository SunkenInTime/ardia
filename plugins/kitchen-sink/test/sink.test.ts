import { test } from "node:test";
import assert from "node:assert/strict";

import { FEED_LIMIT, SINK_THEME, answerFor, appendFeed, badgeCss, chunks, describe, hostOf, nextTheme } from "../src/sink.ts";
import type { BridgeMessage } from "../src/sink.ts";

const message = (topic: string, payload: unknown, requestId: number | null = 1): BridgeMessage => ({
  client: 3,
  topic,
  payload,
  source: "content",
  requestId,
});

test("a page-seen request is answered with a label naming the host", () => {
  assert.deepEqual(answerFor(message("page-seen", { host: "example.com" })), { label: "Kitchen Sink on example.com" });
  assert.deepEqual(answerFor(message("page-seen", { host: 7 })), { label: "Kitchen Sink on this page" });
  assert.deepEqual(answerFor(message("other", null)), { ok: true });
});

test("the feed keeps only the newest lines", () => {
  let feed = appendFeed([], "first", 0);
  for (let at = 1; at <= FEED_LIMIT + 5; at++) feed = appendFeed(feed, `line ${at}`, at);
  assert.equal(feed.length, FEED_LIMIT);
  assert.equal(feed.at(-1)?.line, `line ${FEED_LIMIT + 5}`);
  assert.notEqual(feed[0]?.line, "first");
});

test("the worker streams text a few words at a time", () => {
  assert.deepEqual(chunks("one two three four five", 2), ["one two", "three four", "five"]);
  assert.deepEqual(chunks("   ", 3), []);
  assert.deepEqual(chunks("a b", 0), ["a", "b"]);
});

test("helpers describe messages, hosts and the theme toggle", () => {
  assert.equal(describe({ ...message("pong", null, null), source: "background" }), "extension #3 → pong");
  assert.equal(hostOf("https://github.com/ardia"), "github.com");
  assert.equal(hostOf("not a url"), "");
  assert.equal(nextTheme(SINK_THEME), null);
  assert.equal(nextTheme(null), SINK_THEME);
});

test("the recolored badge style keeps the badge layout with the new background", () => {
  const css = badgeCss("#3a86ff");
  assert.match(css, /background: #3a86ff;/);
  assert.match(css, /^\.kitchen-sink-badge \{/);
  assert.match(css, /z-index: 2147483647;/);
});
