#include <cassert>
#include <cstdio>

#include "ardia/linux/ac_linux_component_extension_policy.h"

namespace policy = ardiacore::linux_app::component_extension;

void TestCanonicalPaths() {
  assert(policy::IsCanonical("/"));
  assert(policy::IsCanonical("/opt/ardia/lib/ardia/Resources/Extensions"));
  assert(!policy::IsCanonical(""));
  assert(!policy::IsCanonical("opt/ardia"));
  assert(!policy::IsCanonical("/opt/ardia/"));
  assert(!policy::IsCanonical("/opt//ardia"));
  assert(!policy::IsCanonical("/opt/./ardia"));
  assert(!policy::IsCanonical("/opt/../ardia"));
  assert(!policy::IsCanonical("/opt/ardia/.."));
  assert(!policy::IsCanonical("/opt/ardia/."));
}

void TestContainment() {
  const char* folder = "/opt/ardia/lib/ardia/Resources/Extensions";
  assert(policy::InsideFolder(folder,
                              "/opt/ardia/lib/ardia/Resources/Extensions/ublock"));
  assert(policy::InsideFolder(
      folder, "/opt/ardia/lib/ardia/Resources/Extensions/ublock/nested"));
  assert(!policy::InsideFolder(folder, folder));
  assert(!policy::InsideFolder(folder,
                               "/opt/ardia/lib/ardia/Resources/Extensions2/x"));
  assert(!policy::InsideFolder(folder,
                               "/opt/ardia/lib/ardia/Resources/extensions/x"));
  assert(!policy::InsideFolder(folder, "/home/someone/ublock"));
  assert(!policy::InsideFolder(
      folder, "/opt/ardia/lib/ardia/Resources/Extensions/../../../../etc"));
  assert(!policy::InsideFolder(
      folder, "/opt/ardia/lib/ardia/Resources/Extensions/./ublock"));
  assert(!policy::InsideFolder(
      folder, "/opt/ardia/lib/ardia/Resources/Extensions//ublock"));
  assert(!policy::InsideFolder("/", "/etc"));
  assert(!policy::InsideFolder("", "/etc"));
  assert(!policy::InsideFolder("relative/Extensions", "relative/Extensions/x"));
}

void TestManifestPlacement() {
  const char* root = "/opt/ardia/lib/ardia/Resources/Extensions/ublock";
  assert(policy::IsManifestOf(
      root, "/opt/ardia/lib/ardia/Resources/Extensions/ublock/manifest.json"));
  assert(!policy::IsManifestOf(
      root,
      "/opt/ardia/lib/ardia/Resources/Extensions/ublock/sub/manifest.json"));
  assert(!policy::IsManifestOf(root, "/home/someone/manifest.json"));
  assert(!policy::IsManifestOf(
      root, "/opt/ardia/lib/ardia/Resources/Extensions/ublock/Manifest.json"));
  assert(!policy::IsManifestOf("/", "//manifest.json"));
  assert(!policy::IsManifestOf("", "/manifest.json"));
  assert(policy::kManifestLimit == 1024 * 1024);
}

int main() {
  TestCanonicalPaths();
  TestContainment();
  TestManifestPlacement();
  std::puts("ok");
  return 0;
}
