import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

export function parseMutants(text) {
  const mutants = [];
  let file = "";
  let edit = null;
  text.split(/\r?\n/).forEach((line, at) => {
    const mutant = mutants.at(-1);
    const where = `line ${at + 1}`;
    if (line.startsWith("== ")) {
      const name = line.slice(3).trim();
      if (!name) throw new Error(`${where} has no name after ==`);
      mutants.push({ name, edits: [] });
      file = "";
      edit = null;
    } else if (!line.trim()) {
      edit = null;
    } else if (!mutant) {
      throw new Error(`${where} comes before the first "== name"`);
    } else if (line.startsWith("-")) {
      if (!file) throw new Error(`${where} needs a line with the file's path before it`);
      if (!edit || edit.after.length) mutant.edits.push((edit = { file, before: [], after: [] }));
      edit.before.push(line.slice(1));
    } else if (line.startsWith("+")) {
      if (!edit) throw new Error(`${where} adds text without a - line that says what it replaces`);
      edit.after.push(line.slice(1));
    } else {
      file = line.trim().replace(/^\.\//, "");
      edit = null;
    }
  });
  if (!mutants.length) throw new Error('the file has no mutant; start each with "== name"');
  for (const { name, edits } of mutants) if (!edits.length) throw new Error(`"${name}" changes nothing`);
  return mutants.map(({ name, edits }) => ({ name, edits: edits.map(({ file, before, after }) => ({ file, before: before.join("\n"), after: after.join("\n") })) }));
}

function countOf(text, wanted) {
  let count = 0;
  for (let at = wanted ? text.indexOf(wanted) : -1; at >= 0; at = text.indexOf(wanted, at + 1)) count++;
  return count;
}

export function applyEdit(text, { file, ...edit }, name) {
  const [before, after] = [edit.before, edit.after].map((part) => (text.includes("\r\n") ? part.replaceAll("\n", "\r\n") : part));
  const found = countOf(text, before);
  if (found !== 1) throw new Error(`"${name}": the - text is in ${file} ${found} times, not once: ${JSON.stringify(before.slice(0, 80))}`);
  if (before === after) throw new Error(`"${name}" puts the same text back in ${file}`);
  return text.replace(before, () => after);
}

function main([source, tree, out, index]) {
  const git = (args, options = {}) => execFileSync("git", ["--literal-pathspecs", ...args], { maxBuffer: 1 << 28, stdio: ["pipe", "pipe", "ignore"], ...options });
  const scratch = mkdtempSync(join(tmpdir(), "agent-run-mutants-"));
  try {
    const mutants = parseMutants(readFileSync(source, "utf8"));
    mutants.forEach(({ name, edits }, at) => {
      const env = { ...process.env, GIT_INDEX_FILE: join(scratch, `index-${at}`) };
      copyFileSync(index, env.GIT_INDEX_FILE);
      const files = new Map();
      for (const edit of edits) {
        if (!files.has(edit.file)) {
          const [mode, type] = git(["ls-tree", tree, "--", edit.file]).toString().split(/\s/);
          if (type !== "blob") throw new Error(`"${name}": ${edit.file} isn't a file in this checkout`);
          files.set(edit.file, { mode, text: git(["cat-file", "blob", `${tree}:${edit.file}`]).toString("latin1") });
        }
        const latin1 = (text) => Buffer.from(text).toString("latin1");
        const held = files.get(edit.file);
        held.text = applyEdit(held.text, { file: edit.file, before: latin1(edit.before), after: latin1(edit.after) }, name);
      }
      for (const [file, { mode, text }] of files) {
        const blob = git(["hash-object", "-w", "--stdin"], { input: Buffer.from(text, "latin1") }).toString().trim();
        git(["update-index", "--cacheinfo", `${mode},${blob},${file}`], { env });
      }
      writeFileSync(join(out, `${at + 1}.patch`), git(["diff-tree", "-r", "-p", "--binary", "--full-index", "--no-renames", tree, git(["write-tree"], { env }).toString().trim()]));
    });
    writeFileSync(join(out, "mutants"), mutants.map(({ name }) => `${name}\n`).join(""));
  } catch (problem) {
    console.error(`run: --mutants: ${problem.message}. Nothing was sent`);
    process.exitCode = 64;
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) main(process.argv.slice(2));
