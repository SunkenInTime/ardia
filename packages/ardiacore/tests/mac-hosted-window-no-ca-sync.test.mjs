import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const patchPath = new URL("../../../engine/patches/chromium-window-hosted-mac.patch", import.meta.url);

function extractBridgePatch(patch) {
  const marker = "\n--- a/components/remote_cocoa/app_shim/native_widget_ns_window_bridge.mm\n";
  const index = patch.indexOf(marker);
  assert.notEqual(index, -1, "chromium-window-hosted-mac.patch must patch native_widget_ns_window_bridge.mm");
  return patch.slice(index);
}

function afterLines(section) {
  return section
    .split("\n")
    .filter((line) => /^[ +](?!\+\+ )/.test(line))
    .map((line) => line.slice(1))
    .join("\n");
}

function toCppCondition(objcExpr) {
  return objcExpr
    .replace(/\[bridged_view_ ardiaEmbeddedSubview\]/g, "bridged_view_->ardiaEmbeddedSubview()")
    .replace(/window_\.visible/g, "window_visible_");
}

function compileAndRun({ visibilityCond, preCommitCheck, resizeCond }) {
  const source = `
    #include <cstdio>

    struct BridgedView {
      bool has_embedded = false;
      bool ardiaEmbeddedSubview() const { return has_embedded; }
    };

    struct Bridge {
      bool window_visible_ = true;
      bool wants_to_be_visible_ = true;
      bool ca_transaction_sync_suppressed_ = false;
      bool content_resized = true;
      bool size_mismatch = true;
      bool alpha_feature = false;
      bool async_live_resize = false;
      BridgedView* bridged_view_ = nullptr;
      int sync_calls = 0;
      int alpha_hides = 0;

      void SetVisibilityState() {
        if (${visibilityCond}) {
          if (alpha_feature) {
            if (!window_visible_ && size_mismatch) {
              alpha_hides++;
            }
          } else {
            sync_calls++;
          }
        }
      }

      bool ShouldWaitInPreCommit() {
        if (!window_visible_ || !wants_to_be_visible_) {
          return false;
        }
        if (ca_transaction_sync_suppressed_) {
          return false;
        }
        ${preCommitCheck}
        return size_mismatch;
      }

      void UpdateWindowGeometry() {
        if (${resizeCond}) {
          if (!async_live_resize) {
            sync_calls++;
          }
        }
      }
    };

    int main() {
      BridgedView embedded{true};
      BridgedView plain{false};

      Bridge hosted;
      hosted.bridged_view_ = &embedded;
      hosted.SetVisibilityState();
      hosted.UpdateWindowGeometry();
      const int hosted_waits = hosted.ShouldWaitInPreCommit() ? 1 : 0;

      Bridge hosted_alpha;
      hosted_alpha.bridged_view_ = &embedded;
      hosted_alpha.window_visible_ = false;
      hosted_alpha.alpha_feature = true;
      hosted_alpha.SetVisibilityState();

      Bridge chrome_window;
      chrome_window.bridged_view_ = &plain;
      chrome_window.SetVisibilityState();
      chrome_window.UpdateWindowGeometry();
      const int chrome_waits = chrome_window.ShouldWaitInPreCommit() ? 1 : 0;

      Bridge no_view;
      no_view.bridged_view_ = nullptr;
      const int no_view_waits = no_view.ShouldWaitInPreCommit() ? 1 : 0;

      printf("%d %d %d %d %d %d",
             hosted.sync_calls,
             hosted_waits,
             hosted_alpha.alpha_hides,
             chrome_window.sync_calls,
             chrome_waits,
             no_view_waits);
    }
  `;
  const scratch = mkdtempSync(join(tmpdir(), "ardia-ca-sync-"));
  try {
    const binary = join(scratch, "ca-sync");
    execFileSync(process.env.CXX ?? "c++", ["-std=c++20", "-x", "c++", "-", "-o", binary], {
      input: source,
      timeout: 60_000,
    });
    return execFileSync(binary, { encoding: "utf8", timeout: 60_000 }).trim();
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

test("hosted Ardia windows skip CATransactionCoordinator sync and pre-commit waits while plain views widgets keep them", () => {
  const patch = readFileSync(patchPath, "utf8");
  assert.match(patch, /^\+- \(NSView\*\)ardiaEmbeddedSubview;$/m, "bridged_content_view.h declares ardiaEmbeddedSubview");

  const bridgeAfter = afterLines(extractBridgePatch(patch));
  const visibilityMatch = bridgeAfter.match(/if \((!ca_transaction_sync_suppressed_[^)]*)\)\s*\{/);
  assert.ok(visibilityMatch, "SetVisibilityState guard must be present in patch");

  const preCommitMatch = bridgeAfter.match(/if \(!bridged_view_[^)]*\)\s*\{\s*return false;\s*\}/);
  assert.ok(preCommitMatch, "ShouldWaitInPreCommit guard must be present in patch");

  const resizeMatch = bridgeAfter.match(/if \((content_resized && window_\.visible && !ca_transaction_sync_suppressed_[^)]*)\)\s*\{/);
  assert.ok(resizeMatch, "UpdateWindowGeometry guard must be present in patch");

  const actual = compileAndRun({
    visibilityCond: toCppCondition(visibilityMatch[1]),
    preCommitCheck: toCppCondition(preCommitMatch[0]),
    resizeCond: toCppCondition(resizeMatch[1]),
  });
  assert.equal(actual, "0 0 0 2 1 0");

  const unpatched = compileAndRun({
    visibilityCond: "!ca_transaction_sync_suppressed_",
    preCommitCheck: "if (!bridged_view_) { return false; }",
    resizeCond: "content_resized && window_visible_ && !ca_transaction_sync_suppressed_",
  });
  assert.equal(unpatched, "2 1 1 2 1 0", "without the patch, hosted windows synchronize and block in pre-commit");
});
