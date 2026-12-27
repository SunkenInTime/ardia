import { appendFileSync } from "node:fs";
import { afterEach, beforeEach } from "node:test";

const file = process.env.ROOT_TEST_PROGRESS;
if (file && process.env.NODE_TEST_CONTEXT) {
  const ids = new WeakMap();
  let last = 0;
  const note = (what, t) => appendFileSync(file, `${JSON.stringify({ [what]: ids.get(t), name: t.fullName })}\n`);
  beforeEach((t) => {
    ids.set(t, ++last);
    note("started", t);
  });
  afterEach((t) => note("finished", t));
}
