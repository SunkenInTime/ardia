import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { APP_SOURCE, PHONE_APP_LIBS, PHONE_APP_SOURCE, PHONE_APP_SOURCES } from "./sql.ts";

const fields = readFileSync(new URL("../../../android/app/src/main/kotlin/com/ardia/android/telemetry/TelemetryFields.kt", import.meta.url), "utf8");
const sent = (name: string) => fields.match(new RegExp(`const val ${name} = "([^"]+)"`))![1]!;
const PHONE_LIB = sent("PHONE_LIB");
const PHONE_SERVICE = sent("PHONE_SERVICE");

test("phone events have their own source and lib, so no Mac section counts them", () => {
  assert.deepEqual(PHONE_APP_SOURCES, [PHONE_SERVICE]);
  assert.deepEqual(PHONE_APP_LIBS, [PHONE_LIB]);
  assert.ok(!APP_SOURCE.includes(PHONE_SERVICE));
  assert.ok(!APP_SOURCE.includes(PHONE_LIB));
  assert.ok(PHONE_APP_SOURCE.includes(`'${PHONE_SERVICE}'`) && PHONE_APP_SOURCE.includes(`'${PHONE_LIB}'`));
});
