#ifndef ARDIA_LINUX_AC_LINUX_COMPONENT_EXTENSION_POLICY_H_
#define ARDIA_LINUX_AC_LINUX_COMPONENT_EXTENSION_POLICY_H_

#include <algorithm>
#include <cstddef>
#include <string>
#include <string_view>

namespace ardiacore::linux_app::component_extension {

inline constexpr std::string_view kResourcesFolder = "Resources";
inline constexpr std::string_view kExtensionsFolder = "Extensions";
inline constexpr std::string_view kManifestName = "manifest.json";
inline constexpr size_t kManifestLimit = 1024 * 1024;

inline bool IsCanonical(std::string_view path) {
  if (path.empty() || path.front() != '/') {
    return false;
  }
  if (path == "/") {
    return true;
  }
  if (path.back() == '/') {
    return false;
  }
  size_t start = 1;
  while (start <= path.size()) {
    const size_t end = std::min(path.find('/', start), path.size());
    const std::string_view part = path.substr(start, end - start);
    if (part.empty() || part == "." || part == "..") {
      return false;
    }
    start = end + 1;
  }
  return true;
}

inline bool InsideFolder(std::string_view folder, std::string_view path) {
  return IsCanonical(folder) && IsCanonical(path) && folder != "/" &&
         path.size() > folder.size() + 1 && path.starts_with(folder) &&
         path[folder.size()] == '/';
}

inline bool IsManifestOf(std::string_view root, std::string_view manifest) {
  return IsCanonical(root) && root != "/" &&
         manifest == std::string(root) + "/" + std::string(kManifestName);
}

}

#endif
