#include "ardia/win/profile_op_policy.h"

#include <cassert>
#include <iostream>

namespace {

using namespace ardia_win::profile_op;

void TestLongPrefixes() {
  assert(WithoutLongPrefix(L"\\\\?\\C:\\Ardia") == L"C:\\Ardia");
  assert(WithoutLongPrefix(L"\\\\?\\UNC\\server\\share\\Ardia") ==
         L"\\\\server\\share\\Ardia");
  assert(WithoutLongPrefix(L"C:\\Ardia") == L"C:\\Ardia");
}

void TestContainment() {
  const std::wstring folder = L"C:\\Program Files\\Ardia\\Resources\\Extensions";
  assert(InsideFolder(folder,
                      L"C:\\Program Files\\Ardia\\Resources\\Extensions\\ublock"));
  assert(InsideFolder(folder,
                      L"\\\\?\\c:\\PROGRAM FILES\\ardia\\resources\\EXTENSIONS\\ublock"));
  assert(InsideFolder(folder + L"\\",
                      L"C:/Program Files/Ardia/Resources/Extensions/ublock/"));
  assert(!InsideFolder(folder, folder));
  assert(!InsideFolder(folder, folder + L"\\"));
  assert(!InsideFolder(folder, L"C:\\Program Files\\Ardia\\Resources\\ExtensionsEvil\\ublock"));
  assert(!InsideFolder(folder, L"C:\\Users\\someone\\AppData\\Local\\Temp\\ublock"));
  assert(!InsideFolder(folder, L"D:\\Program Files\\Ardia\\Resources\\Extensions\\ublock"));
  assert(!InsideFolder(L"", L"C:\\ublock"));
}

void TestManifestPlacement() {
  const std::wstring root = L"C:\\Ardia\\Resources\\Extensions\\ublock";
  assert(IsManifestOf(root, root + L"\\manifest.json"));
  assert(IsManifestOf(root, L"\\\\?\\c:\\ardia\\resources\\extensions\\UBLOCK\\Manifest.JSON"));
  assert(!IsManifestOf(root, L"C:\\Users\\someone\\manifest.json"));
  assert(!IsManifestOf(root, root + L"\\nested\\manifest.json"));
  assert(!IsManifestOf(L"", L"\\manifest.json"));
}

}

int main() {
  TestLongPrefixes();
  TestContainment();
  TestManifestPlacement();
  std::cout << "profile_op_policy_test: all assertions passed\n";
  return 0;
}
