import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

const read = (path) => readFileSync(join(import.meta.dirname, path), "utf8").replaceAll("\r\n", "\n");
const installer = read("../../../packaging/windows/installer/Ardia.iss");
const page = read("../docs/windows-blocked.mdx");
const setting = (pattern) => installer.match(pattern)[1];
const list = (values) => values.map((value) => `"${value}"`).join(", ");
const removeKey = (key) => `Remove-Item -LiteralPath "HKCU:\\${key}" -Recurse -ErrorAction SilentlyContinue`;
const removeValue = (keys, name) => `Remove-ItemProperty -LiteralPath ${list(keys.map((key) => `HKCU:\\${key}`))} -Name "${name}" -ErrorAction SilentlyContinue`;

test("the Windows removal commands are exactly the ones Ardia's installer calls for", () => {
  const entries = [...installer.matchAll(/^Root: HKCU; Subkey: "([^"]+)";.*ValueName: "([^"]*)".*Flags:.*\buninsdelete(key|value)\b/gm)];
  assert.equal(entries.length, installer.match(/\buninsdelete/g).length);
  const typeKey = /^(Software\\Classes\\)(\.\w+)(\\OpenWithProgids)$/;
  const types = entries.filter(([, key]) => typeKey.test(key));
  const expected = entries.filter((entry) => !types.includes(entry)).map(([, key, name, kind]) => (kind === "key" ? removeKey(key) : removeValue([key], name)));
  const typesByProgid = new Map();
  for (const entry of types) {
    assert.equal(entry[3], "value");
    const progid = entry[2];
    if (!typesByProgid.has(progid)) typesByProgid.set(progid, []);
    typesByProgid.get(progid).push(entry);
  }
  for (const [progid, group] of typesByProgid) {
    if (group.length === 1) {
      expected.push(removeValue([group[0][1]], progid));
    } else {
      expected.push(`foreach ($type in ${list(group.map(([, key]) => key.match(typeKey)[2]))}) { ${removeValue([group[0][1].replace(typeKey, "$1$$type$3")], progid)} }`);
    }
  }

  expected.push(removeKey(`Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${setting(/^AppId=\{(.+)$/m)}_is1`));
  expected.push(removeKey(`Software\\Classes\\AppUserModelId\\${setting(/AppUserModelID: "(.+?)"/)}`));

  const run = setting(/LoginItemsKey = '(.+)'/);
  const names = list([setting(/#define LoginItemName "(.+)"/), setting(/#define RetiredLoginItemName "(.+)"/)]);
  const program = `$env:LOCALAPPDATA${setting(/^DefaultDirName=\{localappdata\}(.+)$/m)}\\Ardia.exe`;
  const startsThisCopy = `($run -replace '"' -replace '\\s+--ardia-shell=(webui|rnw)$') -eq "${program}"`;
  expected.push(`foreach ($name in ${names}) { $run = (Get-ItemProperty -LiteralPath "HKCU:\\${run}" -Name "$name" -ErrorAction SilentlyContinue).$name; if (${startsThisCopy}) { ${removeValue([run, setting(/LoginApprovalsKey = '(.+)'/)], "$name")} } }`);

  const blocks = [...page.matchAll(/^ *```[^\n]*\n(.*?)^ *```$/gms)].map(([, block]) => block.trim().split(/\n\s*/).sort());
  assert.deepEqual(blocks, [expected.sort(), [removeKey(setting(/PendingOwnParentKey = '(.+)'/))]]);
});
