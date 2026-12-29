#ifndef ARDIA_DESKTOP_TESTS_EXTENSION_VIEW_STAND_INS_H_
#define ARDIA_DESKTOP_TESTS_EXTENSION_VIEW_STAND_INS_H_

#include <algorithm>
#include <cassert>
#include <functional>
#include <map>
#include <memory>
#include <string>
#include <utility>
#include <vector>

namespace base {
using OnceClosure = std::function<void()>;
template <class F, class... Args>
std::function<void()> BindOnce(F function, Args... args) {
  return [=] { std::invoke(function, args...); };
}
}

struct GURL {
  bool SchemeIs(const char*) const { return is_extension; }
  std::string host() const { return "alpha"; }
  bool is_extension = true;
};
struct Profile {
  bool IsOffTheRecord() const { return incognito; }
  bool incognito = false;
};
namespace content { struct WebContents {}; }
namespace tabs {
struct TabInterface {
  content::WebContents* GetContents() { return &contents; }
  content::WebContents contents;
};
}
struct Browser {
  Profile* GetProfile() const { return profile; }
  bool IsDeleteScheduled() const { return closing; }
  tabs::TabInterface* GetActiveTabInterface() { return has_tab ? &tab : nullptr; }
  Profile* profile;
  bool closing = false;
  bool has_tab = true;
  tabs::TabInterface tab{};
};
using BrowserWindowInterface = Browser;

inline bool extension_enabled = true;
inline bool host_made = true;
inline std::vector<std::string> heard;

namespace extensions {
constexpr char kExtensionScheme[] = "chrome-extension";
struct ExtensionHost {};
struct ExtensionViewHost : ExtensionHost { void CreateRendererSoon() {} };
struct Extension {
  std::string id() const { return name; }
  std::string name = "alpha";
};
struct ExtensionRegistry {
  static ExtensionRegistry* Get(Profile*) { static ExtensionRegistry all; return &all; }
  const ExtensionRegistry& enabled_extensions() const { return *this; }
  const Extension* GetByID(const std::string&) const {
    static const Extension alpha;
    return extension_enabled ? &alpha : nullptr;
  }
};
namespace util {
inline bool IsIncognitoEnabled(const std::string&, Profile*) { return false; }
}
struct ExtensionViewHostFactory {
  template <class... Args>
  static std::unique_ptr<ExtensionViewHost> CreatePopupHost(const Args&...) {
    return host_made ? std::make_unique<ExtensionViewHost>() : nullptr;
  }
  template <class... Args>
  static std::unique_ptr<ExtensionViewHost> CreateSidePanelHost(const Args&...) {
    return CreatePopupHost();
  }
};
}

struct ShowPopupCallback : std::function<void(extensions::ExtensionHost*)> {
  using function::function;
  void Run(extensions::ExtensionHost* shown) const { (*this)(shown); }
};

inline ShowPopupCallback Hear(const std::string& name) {
  return [name](extensions::ExtensionHost* shown) {
    heard.push_back(name + (shown ? " shown" : " failed"));
  };
}

#endif
