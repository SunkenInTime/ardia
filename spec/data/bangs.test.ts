import assert from "node:assert/strict";
import { test } from "node:test";
import bundled from "./bangList.json" with { type: "json" };
import { bangTable, parseLooseJson, slimBangs } from "./bangs.ts";

const filler = Array.from({ length: 1000 }, (_, i) => ({ s: `Site ${i}`, ts: [`site${i}`], u: `https://site${i}.example/?q={searchTerms}` }));

function heliumFile(entries: unknown[]): string {
  const body = JSON.stringify([...entries, ...filler], null, 1).replace(/"\n(\s*)([\]}])/g, '",\n$1$2');
  return `// Generated at 2026-10-14T11:11:02.825Z\n// MIT License\n//\n\n${body}\n`;
}

const fixture = slimBangs(
  heliumFile([
    { s: "GitHub", ts: ["gh", "git", "github"], u: "https://github.com/search?q={searchTerms}" },
    { s: "GitHub Repo", ts: ["ghr"], f: 1, u: "https://github.com/{searchTerms}" },
    { s: "Wikipedia", ts: ["w", "wiki"], u: "https://wikipedia.org/w/index.php?search={searchTerms}" },
    { s: "YouTube", ts: ["yt", "ют"], u: "https://www.youtube.com/results?search_query={searchTerms}" },
    { s: "Zig", ts: ["zig"], u: "https://ziglang.org/documentation/master/std/#?{searchTerms}" },
    { s: "Gmail", ts: ["gmail"], u: "https://mail.google.com/mail/u/0/#search/{searchTerms}" },
    { s: "T3 Chat", ts: ["t3"], u: "https://www.t3.chat/new?q={searchTerms}", sc: "ai" },
    { s: "Microsoft Copilot", ts: ["copilot"], u: "https://copilot.microsoft.com/?q={searchTerms}" },
    { s: "DuckDuckGo AI Chat", ts: ["ddg-chat"], u: "https://duckduckgo.com/?q={searchTerms}&ia=chat&bang=true" },
    { s: "Not a web page", ts: ["ftp"], u: "ftp://example.com/{searchTerms}" },
    { s: "Read the Docs", ts: ["rtfd"], u: "https://{searchTerms}.rtfd.io/" },
    { s: "hypestat", ts: ["hypestat"], u: "https://www.{searchTerms}.hypestat.com/" },
    { s: "No slash", ts: ["noslash"], u: "https://example.com{searchTerms}" },
    { s: "Port", ts: ["port"], u: "https://example.com:{searchTerms}/" },
    { s: "User", ts: ["user"], u: "https://{searchTerms}@example.com/" },
    { s: "Taken", ts: ["gh"], u: "https://taken.example/?q={searchTerms}" },
  ]),
)!;
const table = bangTable(fixture);

test("a trigger finds its site in any case", () => {
  assert.deepEqual(table.get("GH"), { trigger: "gh", name: "GitHub", template: "https://github.com/search?q={searchTerms}", home: "https://github.com/" });
  assert.equal(table.get("ют")?.home, "https://www.youtube.com/");
  assert.equal(table.get("nope"), undefined);
});

test("a template with the terms in its scheme, host, port or user is left out, so the query can't pick the host", () => {
  for (const t of ["rtfd", "hypestat", "noslash", "port", "user"]) assert.equal(table.get(t), undefined, t);
  const stored = bangTable("rtfd\tRead the Docs\t{s}.rtfd.io/\nhs\thypestat\twww.{s}.hypestat.com/\nus\tUser\t{s}@example.com/");
  for (const t of ["rtfd", "hs", "us"]) assert.equal(stored.get(t), undefined, t);
});

test("templates that aren't web pages are left out; every other bang stays, and a trigger keeps its first site", () => {
  assert.equal(table.get("ftp"), undefined);
  assert.equal(table.get("t3")?.name, "T3 Chat");
  assert.equal(table.get("copilot")?.template, "https://copilot.microsoft.com/?q={searchTerms}");
  assert.equal(table.get("gh")?.name, "GitHub");
});

test("Helium's file format: comments, trailing commas and '//' inside strings", () => {
  assert.deepEqual(parseLooseJson('// head\n[\n {"u": "https://a//b", /* c */ "ts": ["x",],},\n // tail\n]\n'), [{ u: "https://a//b", ts: ["x"] }]);
  assert.deepEqual(parseLooseJson('["a\\\\", "b,]", "c\\"//"]'), ["a\\", "b,]", 'c"//']);
});

test("a broken, empty or tiny response is not a bang list", () => {
  for (const body of ["", "<html>oops</html>", "{}", "[]", '[{"s":"A","ts":["a"],"u":"https://a.example/{searchTerms}"}]', heliumFile([]).slice(0, 5000)]) {
    assert.equal(slimBangs(body), null, body.slice(0, 40));
  }
});

test("the bundled list has the common bangs", () => {
  assert.match(bundled.ascii, /^[\x00-\x7f]*$/);
  const [ascii, unicode] = [bangTable(bundled.ascii), bangTable(bundled.unicode)];
  assert.ok(ascii.size + unicode.size > 13000, String(ascii.size + unicode.size));
  assert.equal(unicode.get("ют")?.template, "https://www.youtube.com/results?search_query={searchTerms}");
  assert.equal(ascii.get("gh")?.template, "https://github.com/search?q={searchTerms}");
  assert.equal(ascii.get("w")?.template, "https://wikipedia.org/w/index.php?search={searchTerms}");
  assert.equal(unicode.get("yt")?.home, "https://www.youtube.com/");
  assert.equal(ascii.get("t3")?.name, "T3 Chat");
});
