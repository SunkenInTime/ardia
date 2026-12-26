import { registerHooks } from "node:module";
import * as real from "node:test";

export * from "node:test";

const [part, parts] = process.env.ROOT_TEST_PART.split("/").map(Number);
let seen = 0;

export const test = new Proxy(real.test, {
  apply: (target, self, args) => (seen++ % parts === part - 1 ? Reflect.apply(target, self, args) : Promise.resolve()),
});
export const it = test;
export default test;

registerHooks({
  resolve: (specifier, context, next) => (specifier === "node:test" ? { url: import.meta.url, shortCircuit: true } : next(specifier, context)),
});

process.on("exit", () => {
  if (process.env.NODE_TEST_CONTEXT && seen < parts) {
    console.error(`${process.argv[1]} registers ${seen} tests, too few for ${parts} parts`);
    process.exitCode = 1;
  }
});
