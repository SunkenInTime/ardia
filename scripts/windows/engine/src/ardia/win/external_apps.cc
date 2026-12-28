#include "ardia/win/external_apps.h"

#include <windows.h>

#include <shlwapi.h>

#include <iterator>

#include "base/strings/utf_string_conversions.h"
#include "base/win/scoped_com_initializer.h"

namespace ardia_win {

ardia::desktop::DesktopProgram ProgramForLinks(const std::string& scheme,
                                               const std::string& name) {
  base::win::ScopedCOMInitializer com;
  wchar_t path[1024] = {};
  DWORD length = std::size(path);
  const HRESULT found = ::AssocQueryStringW(
      ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, base::UTF8ToWide(scheme).c_str(),
      nullptr, path, &length);
  return {.name = name,
          .path = SUCCEEDED(found) ? base::WideToUTF8(path) : std::string()};
}

}
