import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const menu = read("../src/ardia/win/context_menu.cc");

test("Windows routes only the bundled Hide Element command to its original page", { skip: process.platform === "win32" }, () => {
  const execute = menu.match(/  void ExecuteCommand\([^]*?\n  \}/)?.[0];
  assert.ok(execute, "the hosted menu handles the selected command");
  const identify = menu.match(/  bool IsHideElement\([^]*?\n  \}/)?.[0];
  assert.ok(identify);
  const extension = read("../../../crates/ui/src/settings/destination.rs").match(/BUNDLED_CONTENT_BLOCKER_ID: &str = "(\w+)"/)[1];
  const item = read("../../../crates/app/resources/ubo.sh").match(/ardiaHideElement: \{[^]*?id: '([^']+)'/)[1];
  const program = `
#include <cassert>
#include <map>
#include <string>
#include <utility>
#include <vector>
struct URL {
  std::string spec() const { return "https://a.test/"; }
  bool SchemeIsHTTPOrHTTPS() const { return true; }
  bool operator==(const URL&) const = default;
};
namespace content {
struct RenderFrameHost {
  bool IsActive() const { return true; }
};
}
struct Document {
  content::RenderFrameHost* frame;
  content::RenderFrameHost* AsRenderFrameHostIfValid() const { return frame; }
};
struct TabState {
  bool bound;
  static TabState* FromWebContents(TabState* tab) { return tab->bound ? tab : nullptr; }
  std::string key() const { return "page"; }
  int document_count() const { return 7; }
  URL GetLastCommittedURL() const { return {}; }
};
namespace extensions {
struct ContextMenuMatcher {
  struct Item { struct { std::string extension_id; } extension_key; std::string string_uid; };
  std::map<int, Item> items;
  static bool IsExtensionsCustomCommandId(int id) { return id >= 10; }
  bool visible = true;
  bool enabled = true;
  bool IsCommandIdVisible(int) const { return visible; }
  bool IsCommandIdEnabled(int) const { return enabled; }
  auto extension_item_map() { return items; }
};
}
namespace base {
struct ListValue : std::vector<double> {
  ListValue& Append(double value) { push_back(value); return *this; }
};
struct DictValue {
  std::map<std::string, std::string> text;
  ListValue point;
  void Set(std::string k, std::string v) { text[k] = v; }
  void Set(std::string k, int v) { text[k] = std::to_string(v); }
  void Set(std::string k, ListValue v) { assert(k == "pointer"); point = v; }
};
}
struct RenderViewContextMenuViews {
  int delegated = 0;
  virtual void ExecuteCommand(int id, int flags) { assert(flags == 42); delegated = id; }
};
struct Menu : RenderViewContextMenuViews {
  bool command_executed_ = false;
  extensions::ContextMenuMatcher extension_items_;
  content::RenderFrameHost frame;
  Document document_{&frame};
  TabState tab{true};
  TabState* source_web_contents_ = &tab;
  struct { URL page_url; bool is_subframe = false; int x = 24, y = 68; } params_;
  double zoom_ = 2;
  int sent = 0;
  void Emit(std::string topic, base::DictValue event) {
    ++sent;
    assert(topic == "bridge" && event.text["event"] == "hideElementFromContextMenu");
    assert(event.text["key"] == "page" && event.text["url"] == "https://a.test/");
    assert(event.text["documentCount"] == "7");
    if (params_.is_subframe) assert(event.point.empty());
    else assert(event.point.size() == 2 && event.point[0] == 12 && event.point[1] == 34);
  }
${identify}
${execute}
};
int main() {
  for (int bits = 0; bits < 256; ++bits) {
    const bool bundled = bits & 1;
    const bool hide = bits & 2;
    const bool extension_command = bits & 4;
    const bool live = bits & 8;
    const bool bound = bits & 16;
    const bool visible = bits & 32;
    const bool enabled = bits & 64;
    Menu menu;
    menu.extension_items_.items[10] = {{bundled ? "${extension}" : "another"}, hide ? "${item}" : "other"};
    menu.extension_items_.visible = visible;
    menu.extension_items_.enabled = enabled;
    menu.params_.is_subframe = bits & 128;
    if (!live) menu.document_.frame = nullptr;
    menu.tab.bound = bound;
    const int command = extension_command ? 10 : 1;
    menu.ExecuteCommand(command, 42);
    const bool ours = extension_command && bundled && hide;
    assert(menu.delegated == (ours ? 0 : command));
    if (ours) menu.ExecuteCommand(command, 42);
    assert(menu.sent == (ours && live && bound && visible && enabled ? 1 : 0));
  }
}
`;
  const dir = mkdtempSync(join(tmpdir(), "ardia-hide-element-"));
  try {
    writeFileSync(join(dir, "menu.cc"), program);
    execFileSync(process.env.CXX ?? "c++", ["-std=c++20", "-Wall", "-Werror", join(dir, "menu.cc"), "-o", join(dir, "menu")]);
    execFileSync(join(dir, "menu"));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
