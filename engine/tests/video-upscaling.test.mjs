import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const core = (name) => readFileSync(new URL(`../../engine/core/src/ardia/core/${name}`, import.meta.url), "utf8");
const source = core("ac_video_upscaling.mm");
const bridge = core("ardiacore_engine.mm");

test("unplugging pauses upscaling on the next update and plugging back in resumes it", { skip: process.platform !== "darwin" && "macOS only" }, () => {
  const scratch = mkdtempSync(join(tmpdir(), "ardia-video-power-"));
  try {
    const binary = join(scratch, "gate");
    const gate = source.match(/const bool global = ([^;]+);/)[1];
    const conditions = source.match(/struct Conditions \{[^}]+\};/)[0];
    const power = source.match(/return \*state;\s*}([^]+?)bool Capturing\(/)[1];
    const setter = source.match(/void SetVideoUpscalingTestConditions[^]+?\n}/)[0];
    const method = bridge.match(/\+ \(void\)setVideoUpscalingTestConditions[^]+?\n}/)[0];
    const program = `
      #import <AppKit/AppKit.h>
      #include <IOKit/ps/IOPSKeys.h>
      #include <IOKit/ps/IOPowerSources.h>
      #include <optional>
      #include <set>
      #include "ardia/core/ac_power_reads.h"
      namespace content { class WebContents; }
      namespace ardiacore {
      ${conditions}
      Conditions state;
      Conditions& State() { return state; }
      bool BackgroundInstance() { return true; }
      bool TestInstance() { return true; }
      ${power}
      bool allowed = false;
      struct { bool isActive = true; } NSApp;
      void VideoUpscalingInputsChanged() {
        allowed = ${gate};
      }
      ${setter}
      }
      @interface Engine : NSObject
      @end
      @implementation Engine
      ${method}
      @end
      int main() {
        for (NSNumber* battery in @[@NO, @YES, @NO]) {
          [Engine setVideoUpscalingTestConditions:@{@"onBattery": battery, @"lowPower": @NO, @"thermalPressure": @NO}];
          if (ardiacore::allowed == battery.boolValue) {
            fprintf(stderr, "onBattery=%d allowed=%d", battery.boolValue, ardiacore::allowed);
            return 1;
          }
        }
        [Engine setVideoUpscalingTestConditions:@{@"onBattery": @NO, @"lowPower": @YES, @"thermalPressure": @NO}];
        if (ardiacore::allowed) return 2;
        [Engine setVideoUpscalingTestConditions:@{@"onBattery": @NO, @"lowPower": @NO, @"thermalPressure": @YES}];
        if (ardiacore::allowed) return 3;
        if (ardiacore::state.power.Answer(true)) return 6;
        [Engine setVideoUpscalingTestConditions:@{@"onBattery": @NO, @"lowPower": @NO, @"thermalPressure": @NO}];
        if (!ardiacore::allowed) return 4;
        [Engine setVideoUpscalingTestConditions:@{@"lowPower": @NO, @"thermalPressure": @NO}];
        if (ardiacore::allowed) return 5;
        if (ardiacore::state.power.Answer(false)) return 7;
        [Engine setVideoUpscalingTestConditions:@{@"lowPower": @NO, @"thermalPressure": @NO}];
        if (!ardiacore::allowed) return 8;
      }
    `;
    execFileSync("clang++", [
      "-std=c++20", "-fobjc-arc", "-I", fileURLToPath(new URL("../../engine/core/src", import.meta.url)), "-x", "objective-c++", "-",
      "-framework", "AppKit", "-framework", "IOKit", "-o", binary,
    ], { input: program, timeout: 60_000 });
    execFileSync(binary);
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
});

test("power source changes recompute the gate and the diagnostic reports the same source", () => {
  assert.match(source, /state\.enabled && !OnBattery\(\) && !LowPower\(\)/);
  assert.match(source, /notify_register_dispatch\(\s*kIOPSNotifyAnyPowerSource,[^;]+dispatch_get_main_queue\(\),\s*\^\(int\)\s*\{[^]*?ReadPower\(\);\s*\}\);/);
  const answered = source.match(/void PowerAnswered\([^)]*\) \{[^]*?\n\}/)?.[0] ?? "";
  assert.match(answered, /VideoUpscalingInputsChanged\(\);\n\}$/);
  assert.doesNotMatch(answered, /OnUpscalingNotification|NeedsRefresh/);
  assert.match(answered, /if \(asked_again\) \{\s*ReadPower\(\);\s*\}/);
  assert.match(source, /@"onBattery"\s*:\s*@\(OnBattery\(\)\)/);
});

test("window and power notifications retry uncertain reads on the UI thread until shutdown", () => {
  const handler = source.match(/void OnUpscalingNotification\(\) \{[^]*?\n\}/)?.[0] ?? "";
  assert.match(source, /usingBlock:\^\(NSNotification\*\) \{\s*OnUpscalingNotification\(\);\s*\}/);
  assert.match(handler, /^void OnUpscalingNotification\(\) \{\s*if \(!content::BrowserThread::CurrentlyOn\(content::BrowserThread::UI\)\) \{\s*content::GetUIThreadTaskRunner\(\{\}\)->PostTask\(FROM_HERE,\s*base::BindOnce\(&OnUpscalingNotification\)\);\s*return;\s*\}/);
  assert.match(handler, /if \(state\.stopped\) \{\s*return;\s*\}\s*if \(state\.power\.NeedsRefresh\(state\.power_source_token\.has_value\(\)\)\) \{\s*ReadPower\(\);\s*\}\s*VideoUpscalingInputsChanged\(\);/);
});

test("a missing power source leaves the battery reading unknown", () => {
  const read = source.match(/std::optional<bool> ReadBatteryPower\(\) \{[^]*?\n\}/)?.[0] ?? "";
  assert.match(read, /if \(!source\) \{\s*CFRelease\(info\);\s*return std::nullopt;/);
});

test("the battery is read on a worker only, never on the main thread", () => {
  assert.equal(source.match(/IOPSCopyPowerSourcesInfo\(/g).length, 1);
  const uses = source.match(/.*\bReadBatteryPower\b.*/g).map((line) => line.trim());
  assert.deepEqual(uses, ["std::optional<bool> ReadBatteryPower() {", "base::BindOnce(&ReadBatteryPower), base::BindOnce(&PowerAnswered));"]);
  assert.match(source, /ThreadPool::PostTaskAndReplyWithResult\(\s*FROM_HERE,\s*\{base::MayBlock\(\)[^;]+CONTINUE_ON_SHUTDOWN\},\s*base::BindOnce\(&ReadBatteryPower\)/);
});

test("engine shutdown and session end stop the power source and window callbacks", () => {
  const stop = source.match(/void StopVideoUpscaling\(\) \{[^]+?\n}/)?.[0] ?? "";
  assert.match(source, /State\(\)\.power_source_token = token;/);
  assert.match(source, /\[State\(\)\.observers addObject:\[center addObserverForName:/);
  assert.match(stop, /state\.stopped = true;/);
  assert.match(stop, /notify_cancel\(\*state\.power_source_token\);/);
  assert.match(stop, /removeObserver:observer\]/);
  assert.match(source, /void Update\(\) \{[^}]+if \(state\.stopped\) \{\s*return;/);
  assert.match(source, /if \(State\(\)\.stopped \|\| State\(\)\.update_posted\) \{\s*return;/);
  assert.match(source, /\^\(int\) \{\s*if \(State\(\)\.stopped\) \{\s*return;/);
  assert.match(source, /void StartVideoUpscaling\(\) \{\s*if \(State\(\)\.stopped\) \{\s*return;/);
  assert.match(bridge, /void OnEngineShuttingDown\(\) \{\s*StopVideoUpscaling\(\);/);
  assert.match(bridge, /void OnSessionEnding\(\) \{\s*StopVideoUpscaling\(\);/);
});
