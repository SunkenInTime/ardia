import assert from "node:assert/strict";
import { test } from "node:test";

import { DIGITS, LOWER, MAX_LENGTH, MIN_LENGTH, SYMBOLS, UPPER, generatePassword, strength, uniformIndex } from "../src/generator.ts";
import { normalizePayload, search, summarize } from "../src/items.ts";
import type { VaultItem } from "../src/items.ts";
import { matchTier, parseOrigin, publicSuffix, rankMatches, registrableDomain, sameOrigin } from "../src/matching.ts";
import { PUBLIC_SUFFIX_RULES, PUBLIC_SUFFIX_VERSION } from "../src/psl.ts";
import { backend } from "./helpers.ts";

test("origins parse scheme, host and port and refuse non-web schemes", () => {
  assert.deepEqual(parseOrigin("https://GitHub.com/login?x=1"), { scheme: "https", host: "github.com", port: 443, origin: "https://github.com" });
  assert.deepEqual(parseOrigin("http://localhost:8080"), { scheme: "http", host: "localhost", port: 8080, origin: "http://localhost:8080" });
  assert.equal(parseOrigin("https://bank.com@evil.com/")?.host, "evil.com");
  assert.equal(parseOrigin("https://evil.com/bank.com")?.host, "evil.com");
  assert.equal(parseOrigin("https://bank.com.")?.host, "bank.com");
  for (const bad of ["javascript:alert(1)", "data:text/html,x", "file:///etc/passwd", "ftp://x.com", "https://", "https://a..b", "https://x.com:99999"]) {
    assert.equal(parseOrigin(bad), null, bad);
  }
});

test("origin mode fills the exact site, its www twin and an http-to-https upgrade only", () => {
  assert.equal(matchTier("https://github.com", "https://github.com/login"), "exact");
  assert.equal(matchTier("https://www.github.com", "https://github.com"), "host");
  assert.equal(matchTier("http://github.com", "https://github.com"), "host");
  assert.equal(matchTier("https://github.com", "http://github.com"), null);
  assert.equal(matchTier("https://github.com", "https://gist.github.com"), null);
  assert.equal(matchTier("https://github.com", "https://github.com.evil.com"), null);
  assert.equal(matchTier("https://github.com", "https://github.com:8443"), null);
  assert.equal(matchTier("https://github.com", "https://notgithub.com"), null);
  assert.equal(matchTier("http://intranet.example", "http://intranet.example"), null);
  assert.equal(matchTier("http://localhost:3000", "http://localhost:3000/login"), "exact");
  assert.equal(matchTier("https://10.0.0.1", "https://10.0.0.1"), "exact");
});

test("the www twin only matches inside one registrable domain, never across a public suffix", () => {
  assert.equal(matchTier("https://www.example.com", "https://example.com"), "host");
  assert.equal(matchTier("https://example.com", "https://www.example.com/login"), "host");
  assert.equal(matchTier("https://www.me.github.io", "https://me.github.io"), "host");
  for (const suffix of ["github.io", "co.uk", "duckdns.org"]) {
    for (const mode of ["origin", "site"] as const) {
      assert.equal(matchTier(`https://www.${suffix}`, `https://${suffix}`, mode), null, `www.${suffix} ${mode}`);
      assert.equal(matchTier(`https://${suffix}`, `https://www.${suffix}`, mode), null, `${suffix} ${mode}`);
    }
  }
});

test("site mode reaches subdomains of the same registrable domain and never across public suffixes", () => {
  assert.equal(matchTier("https://accounts.example.com", "https://login.example.com", "site"), "site");
  assert.equal(matchTier("https://example.co.uk", "https://shop.example.co.uk", "site"), "site");
  assert.equal(matchTier("https://a.co.uk", "https://b.co.uk", "site"), null);
  assert.equal(matchTier("https://alice.github.io", "https://mallory.github.io", "site"), null);
  assert.equal(matchTier("https://shop.co.at", "https://bank.co.at", "site"), null);
  assert.equal(matchTier("https://a.com.pl", "https://b.com.pl", "site"), null);
  assert.equal(matchTier("https://login.example.co.at", "https://shop.example.co.at", "site"), "site");
  assert.equal(registrableDomain("bank.org.ng"), "bank.org.ng");
  assert.equal(registrableDomain("org.ng"), null);
  assert.equal(matchTier("https://10.0.0.1", "https://10.0.0.2", "site"), null);
  assert.equal(registrableDomain("a.b.example.com"), "example.com");
  assert.equal(registrableDomain("co.uk"), null);
  assert.equal(registrableDomain("alice.github.io"), "alice.github.io");
  assert.equal(registrableDomain("localhost"), null);
});

test("site mode never crosses a public suffix the list knows, including hosted ones", () => {
  const pairs: [string, string][] = [
    ["https://bank.com.pl", "https://phish.com.pl"],
    ["https://a.github.io", "https://b.github.io"],
    ["https://bank.co.ve", "https://phish.co.ve"],
    ["https://a.ne.jp", "https://b.ne.jp"],
    ["https://a.ac.jp", "https://b.ac.jp"],
    ["https://a.blogspot.com", "https://b.blogspot.com"],
    ["https://a.shinjuku.tokyo.jp", "https://b.shinjuku.tokyo.jp"],
    ["https://a.act.edu.au", "https://b.act.edu.au"],
    ["https://a.school.sch.uk", "https://b.school.sch.uk"],
    ["https://a.myshopify.com", "https://b.myshopify.com"],
    ["https://a.duckdns.org", "https://b.duckdns.org"],
    ["https://a.webflow.io", "https://b.webflow.io"],
    ["https://a.r2.dev", "https://b.r2.dev"],
    ["https://a.us-east-1.compute.amazonaws.com", "https://b.us-east-1.compute.amazonaws.com"],
  ];
  for (const [saved, page] of pairs) {
    assert.equal(matchTier(saved, page, "site"), null, `${saved} -> ${page}`);
    assert.equal(matchTier(page, saved, "site"), null, `${page} -> ${saved}`);
  }
  assert.equal(registrableDomain("login.bank.com.pl"), "bank.com.pl");
  assert.equal(registrableDomain("constructor.prototype"), "constructor.prototype");
  assert.equal(registrableDomain("a.__proto__"), "a.__proto__");
  assert.equal(matchTier("https://bank.co.jp", "https://login.bank.co.jp", "site"), "site");
  assert.equal(matchTier("https://example.io", "https://app.example.io", "site"), "site");
  assert.equal(matchTier("https://www.bank.co.ve", "https://bank.co.ve", "site"), "host");
  assert.ok(sameOrigin("https://x.com/a", "https://X.com:443/b"));
  assert.ok(!sameOrigin("https://x.com", "http://x.com"));
});

test("matches rank exact over host over site, then most recently used", () => {
  const items = [
    { id: "site", urls: ["https://example.com"], match: "site" as const, lastUsedAt: 9 },
    { id: "old", urls: ["https://login.example.com"], lastUsedAt: 1 },
    { id: "new", urls: ["https://login.example.com"], lastUsedAt: 5 },
    { id: "www", urls: ["https://www.login.example.com"] },
    { id: "other", urls: ["https://other.com"] },
  ];
  assert.deepEqual(
    rankMatches(items, "https://login.example.com/").map((ranked) => [ranked.item.id, ranked.tier]),
    [
      ["new", "exact"],
      ["old", "exact"],
      ["www", "host"],
      ["site", "site"],
    ],
  );
});

test("generated passwords have every requested class, the right length and no look-alikes", async () => {
  const random = (count: number) => backend.random(count);
  for (let n = 0; n < 20; n++) {
    const password = await generatePassword(random, { length: 16 });
    assert.equal(password.length, 16);
    assert.ok([LOWER, UPPER, DIGITS, SYMBOLS].every((group) => [...password].some((char) => group.includes(char))));
    assert.doesNotMatch(password, /[0O1lI]/);
  }
  const plain = await generatePassword(random, { length: MIN_LENGTH, symbols: false, digits: false, upper: false });
  assert.match(plain, /^[a-z]+$/);
  await assert.rejects(generatePassword(random, { length: MIN_LENGTH - 1 }));
  await assert.rejects(generatePassword(random, { length: MAX_LENGTH + 1 }));
  assert.equal(strength("aaaa"), "weak");
  assert.equal(strength(await generatePassword(random)), "strong");
});

test("index sampling rejects biased bytes instead of folding them", async () => {
  const bytes = [255, 254, 253, 10];
  const scripted = async (count: number) => Uint8Array.from({ length: count }, () => bytes.shift() ?? 0);
  assert.equal(await uniformIndex(scripted, 100), 10);
  await assert.rejects(uniformIndex(scripted, 0));
});

test("items normalize, validate and summarize without exposing secrets", () => {
  const login = normalizePayload("login", { title: "GitHub", username: "octo", password: "pw", urls: ["https://github.com"], totp: "JBSWY3DPEHPK3PXP" }, 5);
  assert.equal(login.updatedAt, 5);
  assert.throws(() => normalizePayload("login", { title: "x", urls: ["javascript:alert(1)"] }, 1), /http or https/);
  assert.throws(() => normalizePayload("login", { title: "x", totp: "otpauth://hotp/x?secret=AAAA" }, 1), /time-based/);
  assert.throws(() => normalizePayload("login", { title: "x", totp: "JBSWY3DP" }, 1), /too short/);
  assert.throws(() => normalizePayload("login", { username: "x" }, 1), /title is required/);
  const card = normalizePayload("card", { title: "Visa", number: "4111 1111 1111 1111", expiry: "12/29", code: "123" }, 1);
  assert.throws(() => normalizePayload("card", { title: "Visa", number: "4111", expiry: "12/29" }, 1), /12 to 19/);
  assert.throws(() => normalizePayload("card", { title: "Visa", number: "4111111111111111", expiry: "13/29" }, 1), /MM\/YY/);
  const items: VaultItem[] = [
    { id: "a", kind: "login", version: 1, revision: 1, data: login },
    { id: "b", kind: "card", version: 1, revision: 2, data: card },
    { id: "c", kind: "note", version: 1, revision: 3, data: normalizePayload("note", { title: "Alarm codes", body: "1234" }, 1) },
  ];
  const summaries = items.map(summarize);
  assert.equal(summaries[1].subtitle, "•••• 1111");
  assert.equal(summaries[0].hasTotp, true);
  assert.doesNotMatch(JSON.stringify(summaries), /pw|4111 1111|1234|123"/);
  assert.deepEqual(
    search(items, "git").map((summary) => summary.id),
    ["a"],
  );
  assert.deepEqual(
    search(items, "").map((summary) => summary.id),
    ["c", "a", "b"],
  );
});

test("the bundled list is the full Mozilla Public Suffix List, ICANN and private sections", () => {
  const rules = new Set(PUBLIC_SUFFIX_RULES);
  assert.ok(rules.size > 10_000, `${rules.size} rules`);
  assert.match(PUBLIC_SUFFIX_VERSION, /^\d{4}-\d{2}-\d{2}_/);
  for (const rule of ["com", "co.uk", "act.edu.au", "*.kawasaki.jp", "!city.kawasaki.jp", "github.io", "blogspot.com", "duckdns.org", "webflow.io", "r2.dev", "*.compute.amazonaws.com", "xn--p1ai"]) {
    assert.ok(rules.has(rule), rule);
  }
  assert.ok(!rules.has("weebly.com"), "the current list no longer carries weebly.com");
  assert.ok(PUBLIC_SUFFIX_RULES.every((rule) => rule === rule.toLowerCase() && !/\s/.test(rule) && rule.length > 0));
});

test("public suffixes follow the list's exact, wildcard and exception rules, longest match first", () => {
  const cases: [string, string, string | null][] = [
    ["mail.google.com", "com", "google.com"],
    ["accounts.google.com", "com", "google.com"],
    ["bbc.co.uk", "co.uk", "bbc.co.uk"],
    ["co.uk", "co.uk", null],
    ["gov.act.edu.au", "act.edu.au", "gov.act.edu.au"],
    ["a.b.act.edu.au", "act.edu.au", "b.act.edu.au"],
    ["home.duckdns.org", "duckdns.org", "home.duckdns.org"],
    ["duckdns.org", "duckdns.org", null],
    ["site.webflow.io", "webflow.io", "site.webflow.io"],
    ["shop.weebly.com", "com", "weebly.com"],
    ["bucket.r2.dev", "r2.dev", "bucket.r2.dev"],
    ["ec2-1-2-3-4.us-east-1.compute.amazonaws.com", "us-east-1.compute.amazonaws.com", "ec2-1-2-3-4.us-east-1.compute.amazonaws.com"],
    ["us-east-1.compute.amazonaws.com", "us-east-1.compute.amazonaws.com", null],
    ["octo.github.io", "github.io", "octo.github.io"],
    ["github.io", "github.io", null],
    ["me.blogspot.com", "blogspot.com", "me.blogspot.com"],
    ["www.city.kawasaki.jp", "kawasaki.jp", "city.kawasaki.jp"],
    ["city.kawasaki.jp", "kawasaki.jp", "city.kawasaki.jp"],
    ["shop.ward.kawasaki.jp", "ward.kawasaki.jp", "shop.ward.kawasaki.jp"],
    ["ward.kawasaki.jp", "ward.kawasaki.jp", null],
    ["www.ck", "ck", "www.ck"],
    ["foo.ck", "foo.ck", null],
    ["Mail.Google.COM.", "com", "google.com"],
    ["example.unlisted", "unlisted", "example.unlisted"],
    ["xn--80ak6aa92e.xn--p1ai", "xn--p1ai", "xn--80ak6aa92e.xn--p1ai"],
  ];
  for (const [host, suffix, site] of cases) {
    assert.equal(publicSuffix(host), suffix, `suffix of ${host}`);
    assert.equal(registrableDomain(host), site, `site of ${host}`);
  }
  assert.equal(publicSuffix("10.0.0.1"), null);
  assert.equal(registrableDomain("localhost"), null);
  assert.equal(registrableDomain("a..b"), null);
});

test("site mode joins subdomains of one registrable domain and nothing else", () => {
  assert.equal(matchTier("https://mail.google.com", "https://accounts.google.com", "site"), "site");
  assert.equal(matchTier("https://mail.google.com", "https://accounts.google.com"), null);
  assert.equal(matchTier("https://login.city.kawasaki.jp", "https://www.city.kawasaki.jp", "site"), "site");
  assert.equal(matchTier("https://a.ward.kawasaki.jp", "https://b.ward.kawasaki.jp", "site"), null);
  assert.equal(matchTier("https://home.duckdns.org", "https://evil.duckdns.org", "site"), null);
  assert.equal(matchTier("https://x.ec2.compute.amazonaws.com", "https://y.ec2.compute.amazonaws.com", "site"), null);
});
