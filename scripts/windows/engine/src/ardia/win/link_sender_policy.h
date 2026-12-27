#ifndef ARDIA_WIN_LINK_SENDER_POLICY_H_
#define ARDIA_WIN_LINK_SENDER_POLICY_H_

#include <algorithm>
#include <cwctype>
#include <iterator>
#include <string>
#include <string_view>

namespace ardia_win::link_sender {

inline constexpr std::wstring_view kOpensForOthers[] = {
    L"applicationframehost.exe",
    L"explorer.exe",
    L"openwith.exe",
    L"rundll32.exe",
    L"runtimebroker.exe",
    L"searchhost.exe",
    L"shellexperiencehost.exe",
    L"sihost.exe",
    L"startmenuexperiencehost.exe",
    L"svchost.exe",
};

inline std::wstring FileOf(std::wstring_view path) {
  std::wstring file(path.substr(path.find_last_of(L"\\/") + 1));
  for (wchar_t& unit : file) {
    unit = static_cast<wchar_t>(std::towlower(unit));
  }
  return file;
}

inline std::wstring AppThatSent(std::wstring_view parent,
                                std::wstring_view own) {
  const std::wstring file = FileOf(parent);
  if (file == FileOf(own) ||
      std::find(std::begin(kOpensForOthers), std::end(kOpensForOthers),
                file) != std::end(kOpensForOthers)) {
    return std::wstring();
  }
  return file;
}

}

#endif
