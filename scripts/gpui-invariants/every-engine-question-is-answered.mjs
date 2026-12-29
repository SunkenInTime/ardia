import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { test } from "node:test";
import { functionBody, matches, production, read, root, withoutComments } from "../lib/gpui-source.mjs";

const SHARED = ["engine/ardiacore-desktop/src", "engine/chromium/src"];
const ENGINES = {
  Linux: ["engine/ardiacore-linux/src", ...SHARED],
  Windows: ["scripts/windows/engine/src", ...SHARED],
};

const unread = (name) => `a question named by ${name}`;

function namesPassedOn(text, name, index) {
  const helper = [...text.slice(0, index).matchAll(/\b(\w+)\(([^;{}]*)\)\s*(?:const\s*)?\{/g)].filter(([, , takes]) => new RegExp(`\\b${name}\\b`).test(takes)).at(-1);
  const calls = helper ? [...text.matchAll(new RegExp(`\\b${helper[1]}\\(\\s*(?:"(\\w+)"\\s*[,)]|([^,)]*))`, "g"))].filter((call) => call.index !== helper.index) : [];
  return calls.length ? calls.map(([, literal, passed]) => literal ?? unread(passed.trim())) : [unread(name)];
}

function asked(source) {
  const text = withoutComments(source, ".cc");
  return [...text.matchAll(/"question",\s*(?:"(\w+)"\s*\)|([A-Za-z_]\w*)\s*\)|([^;]*))/g)].flatMap(({ 1: literal, 2: name, 3: other, index }) => {
    if (literal) return [literal];
    return name ? namesPassedOn(text, name, index) : [unread(other.trim())];
  });
}

const EVERY_BRANCH_REFUSES = /\bmatch\b[^{}]*\{\s*(?:[^{}=]*=>\s*(?:return\s+)?None\s*(?:,|(?=\})))+\s*\}/g;

function refuses(code, from) {
  let arm = code.slice(from).trimStart();
  for (let last; last !== arm; ) [last, arm] = [arm, arm.replace(EVERY_BRANCH_REFUSES, "None")];
  if (!arm.startsWith("{")) return /^(?:return\s+)?None\b/.test(arm);
  let depth = 0;
  let statements = "";
  for (const letter of arm) {
    if (letter === "}" && --depth === 0) break;
    if (depth === 1) statements += letter;
    if (letter === "{") depth += 1;
  }
  return /\breturn\s+None\b|(?:^|[;}])\s*None\s*$/.test(statements);
}

const ONLY_THE_DESKTOP_ANSWERS = ["holdsTerminate"];

function unanswered(questions, { desktop, policy }) {
  const own = functionBody(desktop, "answer") ?? "";
  const shared = `${functionBody(policy, "decide") ?? ""}\n${functionBody(policy, "answer_json") ?? ""}`;
  return questions.filter((name) => {
    const places = ONLY_THE_DESKTOP_ANSWERS.includes(name) ? [own] : [own, shared];
    const arms = places.flatMap((code) => [...code.matchAll(new RegExp(`"${name}"\\)?(?:\\s*\\|[^=]*)?\\s*=>`, "g"))].map((arm) => [code, arm.index + arm[0].length]));
    return !arms.length || arms.some(([code, from]) => refuses(code, from));
  });
}

const code = { desktop: production(read("crates/ardia-engine/src/desktop/host_questions.rs")), policy: production(read("crates/ardia-engine/src/policy.rs")) };

test("the app answers every question the Linux and Windows engines ask, since no answer counts as a no (#18597)", () => {
  const questionsOf = (folders) => {
    const sources = execFileSync("git", ["-C", root, "grep", "-lE", "\"question\",", "--", ...folders], { encoding: "utf8" }).trim().split("\n");
    return [...new Set(sources.flatMap((path) => asked(read(path))))].sort();
  };
  const [linux, windows] = [questionsOf(ENGINES.Linux), questionsOf(ENGINES.Windows)];
  for (const name of ["dialogParent", "handleKey", "holdsTerminate", "preHandleKey", "swipeBack"]) assert.ok(linux.includes(name), `Linux asks ${name}`);
  for (const name of ["extensionActionShortcut", "handleKey", "swipeBack"]) assert.ok(windows.includes(name), `Windows asks ${name}`);
  assert.deepEqual(unanswered(linux, code), [], "Linux");
  assert.deepEqual(unanswered(windows, code), [], "Windows");
});

test("the question check reads names on the next line and through a helper, and reports one it can't read", () => {
  assert.deepEqual(asked('question.Set("question",\n    "holdsTerminate");'), ["holdsTerminate"]);
  const helper = 'bool AskKey(const char* name, int at) {\n  question.Set("question", name);\n}\n';
  assert.deepEqual(asked(`${helper}AskKey("handleKey", 1);\nAskKey(\n    "preHandleKey", 2);`), ["handleKey", "preHandleKey"]);
  assert.deepEqual(asked(`${helper}AskKey("handleKey", 1);\nAskKey(chosen, 2);\nAskKey(up ? "a" : "b", 3);`), ["handleKey", "a question named by chosen", 'a question named by up ? "a" : "b"']);
  assert.deepEqual(asked(helper), ["a question named by name"]);
  assert.deepEqual(asked('question.Set("question", std::string("linkToCopy"));\nquestion.Set("question", up ? "a" : "b");'), ['a question named by std::string("linkToCopy"))', 'a question named by up ? "a" : "b")']);
  assert.deepEqual(unanswered(asked(helper), code), ["a question named by name"]);
});

test("the question check notices one that is refused or unknown, wherever it would be answered", () => {
  const refuse = (file, arm, refusal) => {
    const edited = code[file].replace(arm, refusal);
    assert.notEqual(edited, code[file], refusal);
    return { ...code, [file]: edited };
  };
  const held = /Some\("holdsTerminate"\) => \{[^}]*\}/;
  for (const none of ["return None,", "{\n                let policy = self.policy.read().clone();\n                return None;\n            }", "{ drop(payload); return None; }", "{ if busy { log(); } None }", "{ note(); None }", "{ match kind { _ => return None, } }", "{ match kind { Kind::A => None, _ => match other { _ => None } } }"]) {
    assert.deepEqual(unanswered(["dialogParent", "holdsTerminate"], refuse("desktop", held, `Some("holdsTerminate") => ${none}`)), ["holdsTerminate"], none);
  }
  for (const name of ["handleKey", "preHandleKey", "extensionActionShortcut", "swipeBack"]) {
    const arm = new RegExp(`"${name}" =>`);
    assert.deepEqual(unanswered(["dialogParent", name], refuse("policy", arm, `"${name}" => return None, "was" =>`)), [name]);
    assert.deepEqual(unanswered(["dialogParent", name], refuse("policy", arm, '"was" =>')), [name]);
  }
  for (const answer of ["{ if busy { return None; } return Some(held()); }", '{ match kind { Kind::A => return None, _ => return Some(held()), } }\n            Some("later") => { drop(payload); return None; }']) {
    assert.deepEqual(unanswered(["dialogParent", "holdsTerminate"], refuse("desktop", held, `Some("holdsTerminate") => ${answer}`)), [], answer);
  }
  assert.deepEqual(unanswered(["dialogParent", "holdsTerminate"], refuse("desktop", held, "")), ["holdsTerminate"], "the shared policy is out of reach while the app is busy");
  assert.deepEqual(unanswered(["dialogParent", "somethingNew"], code), ["somethingNew"]);
});
