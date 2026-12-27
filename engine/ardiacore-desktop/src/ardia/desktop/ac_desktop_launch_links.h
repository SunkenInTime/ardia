#ifndef ARDIA_DESKTOP_AC_DESKTOP_LAUNCH_LINKS_H_
#define ARDIA_DESKTOP_AC_DESKTOP_LAUNCH_LINKS_H_

#include <algorithm>
#include <cstddef>
#include <string>
#include <string_view>
#include <vector>

namespace ardia::desktop_launch_links {

inline constexpr size_t kLinkBytes = 32 * 1024;

inline bool StartsWithIgnoringCase(std::string_view text, std::string_view lowercase) {
  return text.size() >= lowercase.size() &&
         std::ranges::equal(text.substr(0, lowercase.size()), lowercase, [](char given, char wanted) {
           return (given >= 'A' && given <= 'Z' ? static_cast<char>(given - 'A' + 'a') : given) == wanted;
         });
}

inline bool OpensInTheApp(std::string_view link) {
  const bool printable = std::ranges::none_of(link, [](char c) {
    const unsigned char byte = static_cast<unsigned char>(c);
    return byte <= 0x20 || byte == 0x7f;
  });
  if (!printable || link.size() > kLinkBytes) return false;
  constexpr std::string_view kBlank = "about:blank";
  if (link.size() == kBlank.size() && StartsWithIgnoringCase(link, kBlank)) return true;
  for (const std::string_view scheme : {"ardia://", "chrome://"}) {
    if (link.size() > scheme.size() && StartsWithIgnoringCase(link, scheme)) return true;
  }
  return false;
}

inline std::vector<std::string> InLaunchOrder(const std::vector<std::string>& arguments,
                                              const std::vector<std::string>& read_as) {
  std::vector<std::string> links;
  for (size_t at = 0; at < arguments.size() && at < read_as.size(); ++at) {
    const std::string& link = OpensInTheApp(arguments[at]) ? arguments[at] : read_as[at];
    if (!link.empty()) links.push_back(link);
  }
  return links;
}

}

#endif
