import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

const tearsDownSynchronouslyInRetire = (body) =>
  /\b(?:end_page|removeFromSuperview)\s*\(/.test(body);

test("retiring a macOS WebKit page defers teardown until fullscreen finishes exiting (#18011)", () => {
  assert.equal(
    tearsDownSynchronouslyInRetire("exit_fullscreen_view(&page.web);\n    end_page(&page.web);"),
    true,
  );
  assert.equal(
    tearsDownSynchronouslyInRetire(
      "exit_fullscreen_view(&page.web);\n    quiet(&page.web);\n    end_page(&page.web);\n    complete_retire(tab, page);",
    ),
    true,
  );
  assert.equal(
    tearsDownSynchronouslyInRetire("quiet(&page.web);\n    page.web.removeFromSuperview();"),
    true,
  );
  assert.equal(
    tearsDownSynchronouslyInRetire("quiet(&page.web);\n    complete_retire(tab, page);"),
    false,
  );

  const lifecycle = production(read("crates/webkit/src/page/macos/lifecycle.rs"));
  const retireBody = functionBody(lifecycle, "retire") ?? "";
  assert.ok(retireBody.length > 0, "retire exists");
  assert.equal(
    tearsDownSynchronouslyInRetire(retireBody),
    false,
    "retire must never call end_page or removeFromSuperview directly",
  );
  assert.match(retireBody, /complete_retire\(/, "retire delegates teardown to complete_retire");

  const drainBody = functionBody(lifecycle, "drain_on_exit") ?? "";
  assert.match(drainBody, /drain_retiring_fullscreen_on_exit\(\)/, "drain_on_exit drains deferred fullscreen pages");

  const fullscreen = production(read("crates/webkit/src/page/macos/fullscreen.rs"));
  const completeBody = functionBody(fullscreen, "complete_retire") ?? "";
  assert.match(completeBody, /track_fullscreen_retire\(/, "complete_retire drives FullscreenRetire");
  assert.match(completeBody, /park_retiring_fullscreen\(/, "complete_retire parks fullscreen pages");

  const kvoBody = functionBody(fullscreen, "fullscreen_retire_state_changed") ?? "";
  assert.doesNotMatch(kvoBody, /\bfinish_retire\b/, "KVO handler must never tear down synchronously");
  assert.doesNotMatch(kvoBody, /cancel_retire_selector/, "KVO handler keeps recovery timeout armed until finish_retire");
  assert.match(kvoBody, /schedule_fullscreen_retire_finish\(/, "KVO handler schedules async teardown");
});
