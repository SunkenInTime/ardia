import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { test } from "node:test";
import { read, root } from "../../../scripts/lib/gpui-source.mjs";

const OWN_FILE = "tools/checks/invariants/powershell-reads-a-process-path-once.mjs";
const LISTING = /(?<![\w$-])(?:Get-Process|gps)(?![\w-])/gi;
const INERT = /<#[\s\S]*?#>|(?<![^\s;(){}|])#[^\n]*|@"\r?\n[\s\S]*?\n"@|@'\r?\n[\s\S]*?\n'@|"(?:`[\s\S]|[^"`])*"|'[^']*'/g;
const ARGUMENTS = /(?:`\r?\n|\([^(){}|;]*\)|[^(){}|;\n])*/y;
const NEXT_STAGE = /\)?\s*\|\s*(?:(?:Where-Object|where|Sort-Object|sort|\?)(?![\w-])|(?:Select-Object|select)(?=(?:\s+-(?:First|Last|Skip)\s+[\w$]+|\s+-Unique)+\s*[|)};\n])|(ForEach-Object|foreach|%)(?![\w-]))/iy;
const EXPANDED = /(?<!`)\$\(\$\w+(?:\.\w+)+\)|[^\n"']/g;

const withoutInertText = (code) => code.replace(INERT, (text) => {
  if (/^[<#]/.test(text)) return text.replace(/[^\n]/g, " ");
  return text.replace(/^@?"/.test(text) ? EXPANDED : /[^\n"']/g, (part) => (part.length > 1 ? part : "x"));
});

const blockEnd = (code, start) => {
  let depth = 0;
  for (let at = start; at < code.length; at++) {
    if (code[at] === "{") depth++;
    else if (code[at] === "}" && --depth === 0) return at;
  }
  return code.length;
};

const ownText = (block) => {
  let depth = 0;
  return block.replace(/[{}]|[^{}]+/g, (part) => {
    if (part === "{") depth++;
    else if (part === "}") depth--;
    return part.length > 1 && depth === 0 ? part : part.replace(/[^\n]/g, " ");
  });
};

const pipelineBlocks = (code, start) => {
  const blocks = [];
  let at = start;
  const take = (pattern) => {
    pattern.lastIndex = at;
    const found = pattern.exec(code);
    if (found) at = pattern.lastIndex;
    return found;
  };
  take(ARGUMENTS);
  for (let stage = take(NEXT_STAGE); stage; stage = stage[1] ? null : take(NEXT_STAGE)) {
    take(ARGUMENTS);
    while (code[at] === "{") {
      const end = blockEnd(code, at);
      blocks.push({ at: at + 1, text: ownText(code.slice(at + 1, end)) });
      at = end + 1;
      take(ARGUMENTS);
    }
  }
  return blocks;
};

const readTwice = (path, text) => {
  const whole = /\.psm?1$/i.test(path) ? withoutInertText(text) : null;
  return [...(whole ?? text).matchAll(LISTING)].flatMap(({ 0: name, index }) => {
    const code = whole ?? text.slice(0, index).replace(/[^\n]/g, " ") + withoutInertText(text.slice(index));
    return pipelineBlocks(code, index + name.length).flatMap((block) => ["Path", "MainModule"].flatMap((property) => {
      const reads = [...block.text.matchAll(new RegExp(`\\$(?:_|PSItem)\\.${property}\\b`, "gi"))];
      return reads.length > 1 ? [`${path}:${code.slice(0, block.at + reads[0].index).split("\n").length} ${property}`] : [];
    }));
  });
};

test("PowerShell reads a process's path once, since it turns null when the process ends between two reads (#19146)", () => {
  for (const line of [
    'Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith("$folder\\") }',
    "Get-Process -ErrorAction SilentlyContinue | ? { $PSItem.path -and $PSItem.Path.StartsWith($folder) }",
    "Get-Process | Where-Object { $_.Path -and $psitem.Path.StartsWith($folder) }",
    "Get-Process | Where-Object {\n  $_.Path -and\n  $_.Path.StartsWith($folder)\n}",
    "Get-Process -Id (Get-Content $file) |\n  Where-Object Id | Sort-Object Id | Select-Object -First 5 |\n  Where-Object { $_.Path -and $_.Path.StartsWith($folder) }",
    "@(Get-Process) | Where-Object -FilterScript { $_.Path -and $_.Path.StartsWith($folder) }",
    "Get-Process | ForEach-Object { $_.Path -and $_.Path.ToLower() }",
    "Get-Process | Where-Object { $_.MainModule -and $_.MainModule.FileName.StartsWith($folder) }",
    'Get-Process | Where-Object { $_.Path.StartsWith("C:\\Apps\\}") -and $_.Path.EndsWith("exe") }',
    "Get-Process | Where-Object { $_.Path.StartsWith('it''s }') -and $_.Path.EndsWith('exe') }",
    'Get-Process | Where-Object { $_.Path.StartsWith("a`"}") -and $_.Path.EndsWith("exe") }',
    'Get-Process | Where-Object { $_.Path -and "$($_.Path)".StartsWith($folder) }',
    "Get-Process | ForEach-Object { $_.Path; $files | Where-Object { $_.Path }; $_.Path }",
    "Get-Process | Select-Object -First 1 | Where-Object { $_.Path -and $_.Path.StartsWith($folder) }",
  ]) {
    assert.equal(readTwice("a.ps1", line).length, 1, line);
    assert.equal(readTwice("a.mjs", `it's(\`${line}\`)`).length, 1, line);
  }
  assert.deepEqual(readTwice("a.ps1", "$x = @\"\nit's {\n\"@\nGet-Process | ? { $_.Path -and $_.Path.Length }"), ["a.ps1:4 Path"]);
  for (const line of [
    "Get-Process | Where-Object { $p = $_.Path; $p -and $p.StartsWith($folder) }",
    'Get-Process | Where-Object { $p = $_.Path; $p -and $p.StartsWith("C:\\Apps\\{") } | Where-Object { $p = $_.Path; $p -and $p.EndsWith("exe") }',
    "Get-Process | Where-Object { $_.Path -and $_.Id }; $b | Where-Object { $_.Path -and $_.Path.Length }",
    "Get-Process\n$b | Where-Object { $_.Path -and $_.Path.Length }",
    "Get-Process | ForEach-Object { $p = $_.Path; $files | Where-Object { $_.Path -and $_.Path -ne $p } }",
    "Get-Process | ForEach-Object { Get-Item $_.Path } | Where-Object { $_.Path -and $_.Path.Length }",
    "Get-Process | Select-Object Path | Where-Object { $_.Path -and $_.Path.StartsWith($folder) }",
    "Get-Process | Where-Object { $p = $_.Path; $p -ne '$_.Path' -and $p -ne \"`$_.Path\" }",
    "Get-Process | Where-Object { $_.Path.StartsWith('$_.Path') }",
    "Get-Process | ForEach-Object { Get-PeFiles $root | Where-Object { $_.Path -and (Test-Path -LiteralPath $_.Path) } }",
    "$proc = Get-Process -Id 1; $proc = [pscustomobject]@{ Path = $x }; if ($proc.Path) { $proc.Path.ToLower() }",
    "Get-Process | Where-Object {\n  # $_.Path }\n  <# $_.Path\n  { #>\n  $_.Path\n}",
    "# Get-Process | Where-Object { $_.Path -and $_.Path.Length }",
    "'Get-Process | Where-Object { $_.Path -and $_.Path.Length }'",
    "Get-Process\nforeach ($file in @(Get-PeFiles $root)) { if ($file.Path -and (Test-Path -LiteralPath $file.Path)) { $file } }",
    "Get-Process\nGet-PeFiles $root | Where-Object { $_.Path -and (Test-Path -LiteralPath $_.Path) }",
  ]) assert.deepEqual(readTwice("a.ps1", line), [], line);
  const files = execFileSync("git", ["ls-files", "-z", "--", "*.ps1", "*.psm1", "scripts/*.mjs", "scripts/*.py", "scripts/*.sh", ".github/*.yml", "crates/*.rs", "third_party/gpui/*.rs"], { cwd: root, encoding: "utf8", maxBuffer: 1 << 26 }).split("\0").filter((path) => path && path !== OWN_FILE);
  for (const path of ["scripts/build/windows/installer-check.ps1", "scripts/build/windows/keep-in-front.ps1", "scripts/dev/agent/film-flow-windows.mjs"]) assert.ok(files.includes(path), path);
  assert.deepEqual(files.flatMap((path) => readTwice(path, read(path))), [], "read it once: { $p = $_.Path; $p -and $p.StartsWith(...) }");
});
