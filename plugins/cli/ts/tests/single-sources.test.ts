import { describe, expect, test } from "bun:test";
import fs from "node:fs";
import path from "node:path";
import ts from "typescript";

const SRC = path.join(import.meta.dir, "..", "src");
const ENGINE = "browse/engine/step.ts";
const COMMANDS_MODULE = /(?:^|\/)commands\/(?:index|all)\.ts$/u;

function sources(): Map<string, ts.SourceFile> {
  const found = new Map<string, ts.SourceFile>();
  const walk = (dir: string): void => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.name.endsWith(".ts")) {
        const relative = path.relative(SRC, full).split(path.sep).join("/");
        found.set(relative, ts.createSourceFile(relative, fs.readFileSync(full, "utf8"), ts.ScriptTarget.ES2022, true));
      }
    }
  };
  walk(SRC);
  return found;
}

const FILES = sources();

function resolvesToCommands(file: string, specifier: string): boolean {
  if (!specifier.startsWith(".")) return false;
  return COMMANDS_MODULE.test(path.posix.normalize(path.posix.join(path.posix.dirname(file), specifier)));
}

function dispatchUses(file: string, source: ts.SourceFile): string[] {
  const uses: string[] = [];
  const namespaces = new Set<string>();
  const where = (node: ts.Node) => `${file}:${source.getLineAndCharacterOfPosition(node.getStart()).line + 1}`;
  const visit = (node: ts.Node): void => {
    if (ts.isImportDeclaration(node) && ts.isStringLiteral(node.moduleSpecifier) && resolvesToCommands(file, node.moduleSpecifier.text)) {
      const bindings = node.importClause?.namedBindings;
      if (bindings && ts.isNamespaceImport(bindings)) namespaces.add(bindings.name.text);
      if (bindings && ts.isNamedImports(bindings)) {
        for (const element of bindings.elements) if ((element.propertyName ?? element.name).text === "dispatch") uses.push(`${where(element)} imports dispatch`);
      }
    }
    if (ts.isCallExpression(node) && node.expression.kind === ts.SyntaxKind.ImportKeyword) {
      const [specifier] = node.arguments;
      if (specifier && ts.isStringLiteral(specifier) && resolvesToCommands(file, specifier.text)) {
        let outer: ts.Node = node.parent;
        while (ts.isAwaitExpression(outer) || ts.isParenthesizedExpression(outer)) outer = outer.parent;
        if (ts.isPropertyAccessExpression(outer) && outer.name.text === "dispatch") uses.push(`${where(outer)} reaches dispatch through import()`);
      }
    }
    if (ts.isPropertyAccessExpression(node) && ts.isIdentifier(node.expression) && namespaces.has(node.expression.text) && node.name.text === "dispatch") {
      uses.push(`${where(node)} calls ${node.expression.text}.dispatch`);
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  return uses;
}

function declarations(name: string): string[] {
  const found: string[] = [];
  for (const [file, source] of FILES) {
    if (!file.startsWith("browse/")) continue;
    for (const statement of source.statements) {
      const names = ts.isFunctionDeclaration(statement) ? [statement.name] : ts.isVariableStatement(statement) ? statement.declarationList.declarations.map((declaration) => declaration.name) : [];
      if (names.some((declared) => declared !== undefined && ts.isIdentifier(declared) && declared.text === name)) found.push(file);
    }
  }
  return found.sort();
}

function identifiers(names: readonly string[]): string[] {
  const found: string[] = [];
  for (const [file, source] of FILES) {
    const visit = (node: ts.Node): void => {
      if (ts.isIdentifier(node) && names.includes(node.text)) found.push(`${file}: ${node.text}`);
      ts.forEachChild(node, visit);
    };
    visit(source);
  }
  return found;
}

describe("one source for each piece of shared plumbing", () => {
  test("only the session engine calls the command dispatcher, so every surface runs commands the same way", () => {
    const outside = [...FILES].filter(([file]) => file !== ENGINE).flatMap(([file, source]) => dispatchUses(file, source));
    expect(outside).toEqual([]);
    expect(dispatchUses(ENGINE, FILES.get(ENGINE) as ts.SourceFile)).toEqual([expect.stringContaining("imports dispatch")]);
  });

  test("the guard sees every way a module could reach the dispatcher", () => {
    const probe = (text: string) => dispatchUses("browse/daemon/probe.ts", ts.createSourceFile("probe.ts", text, ts.ScriptTarget.ES2022, true));
    expect(probe('import { dispatch } from "../commands/index.ts";')).toHaveLength(1);
    expect(probe('import { dispatch as run } from "../commands/all.ts";')).toHaveLength(1);
    expect(probe('import * as commands from "../commands/index.ts"; commands.dispatch(a, b, c);')).toHaveLength(1);
    expect(probe('const run = (await import("../commands/index.ts")).dispatch;')).toHaveLength(1);
    expect(probe('import { hooks } from "../commands/index.ts"; this.dispatch(a);')).toEqual([]);
  });

  test("the Python-port max/or shims stay gone", () => {
    expect(identifiers(["pyMax", "pyOr"])).toEqual([]);
  });

  test("timeouts, command limits and queue waits are parsed and declared in limits.ts alone", () => {
    for (const name of ["QUEUE_WAIT", "BEHIND_SCRIPT_WAIT", "COMMAND_LIMIT", "LIMIT_MARGIN", "SCRIPT_DEFAULT", "DEFAULT_TIMEOUT_MS", "LONG_COMMANDS", "secondsOf", "plainNumber", "givenTimeout", "commandLimit", "queueWait"]) {
      expect({ name, files: declarations(name) }).toEqual({ name, files: ["browse/limits.ts"] });
    }
    expect(declarations("answerDeadline")).toEqual(["browse/deadline.ts"]);
  });

  test("read and read-urls share one in-tab fetch, one HTML sniff and one extraction", () => {
    for (const name of ["FETCH_ALL", "fetchInTab", "overallSeconds", "blockedReason", "contentOf", "looksHtml", "inTabFetchOf", "fetchingPage"]) {
      expect({ name, files: declarations(name) }).toEqual({ name, files: ["browse/read/tabfetch.ts"] });
    }
    const sniffers = [...FILES].filter(([, source]) => source.text.includes("<(?:!doctype|html|head|body)")).map(([file]) => file);
    expect(sniffers).toEqual(["browse/read/tabfetch.ts"]);
    const readImportsCommand = [...FILES]
      .filter(([file]) => file.startsWith("browse/read/"))
      .filter(([, source]) => source.statements.some((statement) => ts.isImportDeclaration(statement) && ts.isStringLiteral(statement.moduleSpecifier) && statement.moduleSpecifier.text.endsWith("commands/read-urls.ts")))
      .map(([file]) => file);
    expect(readImportsCommand).toEqual([]);
  });
});
