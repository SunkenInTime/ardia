import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const sources = fileURLToPath(new URL("../src", import.meta.url));
const host = readFileSync(join(sources, "ardia/win/host.cc"), "utf8");
const regionCode = host.slice(host.indexOf("\nint Scaled("), host.indexOf("\nbool IsArranged("));
const shapeCode = host.slice(host.search(/\n(void|bool) Shape\(HWND window,/), host.indexOf("\nstd::string Text("));
const constants = host.match(/^constexpr int kCombineError = .*$/m)?.[0] ?? "";

const GDI = `
#include <cmath>
#include <cstdio>
#include <optional>
#include <set>
#include <type_traits>
#include <vector>

#include "ardia/win/region_shape.h"

#define TRUE 1
using BOOL = int;
using DWORD = unsigned;
struct RECT { int left, top, right, bottom; };
struct RGNDATAHEADER { DWORD dwSize, iType, nCount, nRgnSize; RECT rcBound; };
struct RGNDATA { RGNDATAHEADER rdh; char Buffer[1]; };
constexpr DWORD RDH_RECTANGLES = 1;
constexpr int RGN_DIFF = 4;
struct FakeRegion { int cuts = 0; };
using HRGN = FakeRegion*;
struct FakeWindow { HRGN region = nullptr; };
using HWND = FakeWindow*;

std::set<HRGN> live;
int made_from_rows = 0, combined = 0;
int refused_from_rows = 0, refused_combine = 0;
bool refuse_empty = false, refuse_set = false, refuse_clear = false;
int stray_deletes = 0, clears = 0, installs = 0;

HRGN Make() { return *live.insert(new FakeRegion).first; }
HRGN CreateRectRgn(int, int, int, int) { return refuse_empty ? nullptr : Make(); }
HRGN ExtCreateRegion(const void*, DWORD, const RGNDATA*) {
  return ++made_from_rows == refused_from_rows ? nullptr : Make();
}
int CombineRgn(HRGN into, HRGN from, HRGN cut, int) {
  if (!live.count(into) || !live.count(from) || !live.count(cut) || ++combined == refused_combine) {
    return 0;
  }
  ++into->cuts;
  return 3;
}
int SetWindowRgn(HWND window, HRGN region, BOOL) {
  if (!region) {
    ++clears;
  }
  if (region ? refuse_set || !live.erase(region) : refuse_clear) {
    return 0;
  }
  if (region) {
    ++installs;
  }
  delete window->region;
  window->region = region;
  return 1;
}
int DeleteObject(HRGN region) {
  if (!live.erase(region)) {
    ++stray_deletes;
    return 0;
  }
  delete region;
  return 1;
}

namespace base {
struct Value;
using ListValue = std::vector<Value>;
struct Value {
  std::optional<double> number;
  ListValue list;
  std::optional<double> GetIfDouble() const { return number; }
  const ListValue* GetIfList() const { return number ? nullptr : &list; }
};
}
`;

const SCENARIOS = `
int failures = 0;

void Check(bool ok, const char* scenario, const char* what) {
  if (!ok) {
    std::fprintf(stderr, "%s: %s\\n", scenario, what);
    ++failures;
  }
}

base::Value Hole(double left) {
  base::Value hole;
  for (double number : {left, 10.0, 40.0, 40.0, 8.0}) {
    hole.list.push_back({number, {}});
  }
  return hole;
}

template <typename Window>
bool Place(Window window, const ardia_win::region_shape::Corners& corners, const base::ListValue* holes) {
  made_from_rows = combined = 0;
  if constexpr (std::is_void_v<decltype(ardia_win::Shape(window, 0, 0, 800, 600, corners, holes, 1.0))>) {
    ardia_win::Shape(window, 0, 0, 800, 600, corners, holes, 1.0);
    return true;
  } else {
    return ardia_win::Shape(window, 0, 0, 800, 600, corners, holes, 1.0);
  }
}

bool Show(FakeWindow* window) {
  const base::ListValue holes{Hole(10), Hole(100)};
  return Place(window, {12, 12, 12, 12}, &holes);
}

bool Uncut(FakeWindow* window) {
  return Place(window, {}, nullptr);
}

void Allow() {
  refused_from_rows = refused_combine = 0;
  refuse_empty = refuse_set = refuse_clear = false;
}

bool EmptyHole(FakeWindow* window) {
  const base::ListValue holes{base::Value{std::nullopt, {{10, {}}, {10, {}}, {0, {}}, {0, {}}}}};
  return Place(window, {}, &holes);
}

void Refused(const char* scenario, void (*refuse)(), bool (*place)(FakeWindow*) = Show) {
  for (bool already_cut : {false, true}) {
    for (bool clear_fails : {false, true}) {
      Allow();
      FakeWindow window;
      if (already_cut) {
        Check(Show(&window) && window.region && window.region->cuts == 2, scenario, "initial cut failed");
      }
      refuse();
      refuse_clear = clear_fails;
      clears = installs = 0;
      const int attempts = already_cut && !clear_fails ? 1000 : 1;
      bool ok = false;
      for (int placement = 0; placement < attempts; ++placement) {
        ok = place(&window) || ok;
      }
      Check(!ok, scenario, "tab.show still answers ok");
      Check(live.empty(), scenario, "a refused cut leaks a region");
      Check(!installs, scenario, "a partial region reached the window");
      Check(clears == attempts, scenario, "a failed placement did not request exactly one clear");
      Check(bool(window.region) == (already_cut && clear_fails), scenario, "unexpected window region after failure");
      Allow();
      const int expected_cuts = place == EmptyHole ? 1 : 2;
      Check(place(&window) && window.region && window.region->cuts == expected_cuts, scenario, "retry missed a cut");
      Check(Uncut(&window) && !window.region && live.empty(), scenario, "the page keeps its old cut");
      for (HRGN region : live) {
        delete region;
      }
      live.clear();
      delete window.region;
    }
  }
}

int main() {
  FakeWindow window;
  Check(Show(&window) && window.region, "refused clear", "initial cut failed");
  refuse_clear = true;
  Check(!Uncut(&window) && window.region && live.empty(), "refused clear", "the refusal was lost");
  Allow();
  Check(Uncut(&window) && !window.region, "refused clear", "retry failed");
  Refused("SetWindowRgn refused", [] { refuse_set = true; });
  Refused("first CombineRgn returned ERROR", [] { refused_combine = 1; });
  Refused("second CombineRgn returned ERROR", [] { refused_combine = 2; });
  Refused("GDI refused the page's rounded region", [] { refused_from_rows = 1; });
  Refused("GDI refused the first hole", [] { refused_from_rows = 2; });
  Refused("GDI refused the second hole", [] { refused_from_rows = 3; });
  Refused("GDI refused an empty hole", [] { refuse_empty = true; }, EmptyHole);
  Check(!stray_deletes, "region ownership", "a region the window owns, or no region, was deleted");
  return failures ? 1 : 0;
}
`;

test("a page Windows refuses to cut stays whole, leaks no region and is reported", { skip: process.platform === "win32" }, () => {
  const scratch = mkdtempSync(join(tmpdir(), "ardia-page-shape-"));
  try {
    const source = join(scratch, "shape.cc");
    const binary = join(scratch, "shape");
    writeFileSync(source, [GDI, "namespace ardia_win {", constants, regionCode, shapeCode, "}", SCENARIOS].join("\n"));
    execFileSync(process.env.CXX ?? "c++", ["-std=c++20", "-Wall", "-Wextra", "-Werror", "-I", sources, source, "-o", binary]);
    execFileSync(binary, { stdio: ["ignore", "pipe", "pipe"] });
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
});
