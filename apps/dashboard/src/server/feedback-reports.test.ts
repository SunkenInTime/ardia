import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { safeIssueLink, withStatus, type Report } from "./feedback-reports";

const realFetch = globalThis.fetch;

afterEach(() => {
  globalThis.fetch = realFetch;
});

function serve(broken: RegExp) {
  globalThis.fetch = (async (input: string | URL | Request) => {
    const { pathname } = new URL(String(input instanceof Request ? input.url : input));
    if (broken.test(pathname)) return new Response("", { status: 502 });
    const number = Number(/\/issues\/(\d+)$/.exec(pathname)?.[1]);
    if (number) return Response.json({ number, state: "closed", state_reason: "completed", closed_at: "2026-11-02T00:00:00Z", title: "", html_url: "" });
    if (pathname.endsWith("/releases") || pathname.endsWith("/stargazers/history")) return Response.json([]);
    return Response.json({ stargazers_count: 1, forks_count: 1, subscribers_count: 1, open_issues_count: 1, pushed_at: "" });
  }) as typeof fetch;
}

const report = (issueNumber: number | null) => ({ at: 0, person: "", channel: "stable", issueNumber }) as Report;

test("a report whose releases or issue GitHub didn't give is unknown, and the page is told", async () => {
  serve(/\/releases$/);
  const noReleases = await withStatus([report(1), report(null)]);
  assert.deepEqual(noReleases.reports.map((r) => r.status.state), ["unknown", "no-issue"]);
  assert.match(noReleases.githubProblem, /GitHub/);

  serve(/\/issues\/2$/);
  const noIssue = await withStatus([report(1), report(2)]);
  assert.deepEqual(noIssue.reports.map((r) => r.status.state), ["unreleased", "unknown"]);
  assert.match(noIssue.githubProblem, /GitHub/);

  assert.equal((await withStatus([report(1)])).githubProblem, "");
});

test("safeIssueLink keeps canonical ardia issue URLs and rejects phishing or foreign URLs", () => {
  assert.deepEqual(safeIssueLink("42", ""), {
    issueNumber: 42,
    issueUrl: "https://github.com/ardia-browser/ardia/issues/42",
  });
  assert.deepEqual(safeIssueLink("", "https://github.com/ardia-browser/ardia/issues/99"), {
    issueNumber: 99,
    issueUrl: "https://github.com/ardia-browser/ardia/issues/99",
  });
  assert.deepEqual(safeIssueLink("123", "https://evil.example/login"), {
    issueNumber: 123,
    issueUrl: "https://github.com/ardia-browser/ardia/issues/123",
  });
  assert.deepEqual(safeIssueLink("", "https://evil.example/issues/123"), {
    issueNumber: null,
    issueUrl: "",
  });
  assert.deepEqual(safeIssueLink("", "https://github.com/evil/repo/issues/5"), {
    issueNumber: null,
    issueUrl: "",
  });
  assert.deepEqual(safeIssueLink("", "javascript:alert(1)"), {
    issueNumber: null,
    issueUrl: "",
  });
  assert.deepEqual(safeIssueLink("0", "https://evil.example/phish"), {
    issueNumber: null,
    issueUrl: "",
  });
});
