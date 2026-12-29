#ifndef ARDIA_WIN_PROFILE_OP_POLICY_H_
#define ARDIA_WIN_PROFILE_OP_POLICY_H_

#include <cwctype>
#include <string>
#include <string_view>

namespace ardia_win::profile_op {

inline constexpr std::wstring_view kManifestName = L"manifest.json";
inline constexpr size_t kManifestLimit = 1024 * 1024;

inline std::wstring WithoutLongPrefix(std::wstring_view path) {
  constexpr std::wstring_view kLongUnc = L"\\\\?\\UNC\\";
  constexpr std::wstring_view kLong = L"\\\\?\\";
  if (path.starts_with(kLongUnc)) {
    return L"\\\\" + std::wstring(path.substr(kLongUnc.size()));
  }
  if (path.starts_with(kLong)) {
    return std::wstring(path.substr(kLong.size()));
  }
  return std::wstring(path);
}

inline std::wstring Folded(std::wstring_view path) {
  std::wstring folded = WithoutLongPrefix(path);
  for (wchar_t& unit : folded) {
    unit = unit == L'/' ? L'\\' : static_cast<wchar_t>(std::towlower(unit));
  }
  while (folded.size() > 3 && folded.back() == L'\\') {
    folded.pop_back();
  }
  return folded;
}

inline bool InsideFolder(std::wstring_view folder, std::wstring_view path) {
  const std::wstring outer = Folded(folder);
  const std::wstring inner = Folded(path);
  return !outer.empty() && inner.size() > outer.size() + 1 &&
         inner.starts_with(outer) && inner[outer.size()] == L'\\';
}

inline bool IsManifestOf(std::wstring_view root, std::wstring_view manifest) {
  const std::wstring folded_root = Folded(root);
  return !folded_root.empty() &&
         Folded(manifest) ==
             folded_root + L"\\" + Folded(kManifestName);
}

}

#endif
