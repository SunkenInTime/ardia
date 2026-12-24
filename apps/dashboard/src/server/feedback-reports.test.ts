import assert from "node:assert/strict";
import { test } from "node:test";
import { safeIssueLink } from "./feedback-reports";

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
