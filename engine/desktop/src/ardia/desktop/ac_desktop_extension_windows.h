#ifndef ARDIA_DESKTOP_AC_DESKTOP_EXTENSION_WINDOWS_H_
#define ARDIA_DESKTOP_AC_DESKTOP_EXTENSION_WINDOWS_H_

#include <cstddef>
#include <cstdint>
#include <map>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

#include "ardia/desktop/ac_desktop_extension_tab_shows.h"
#include "base/functional/callback.h"
#include "base/memory/raw_ref.h"
#include "base/memory/weak_ptr.h"
#include "base/values.h"
#include "chrome/browser/extensions/ardia_app_windows.h"
#include "ui/gfx/geometry/rect.h"
#include "ui/gfx/geometry/size.h"

class BrowserWindowInterface;
class Profile;

namespace content {
class WebContents;
}

namespace ardia::desktop {

inline constexpr char kExtensionWindowsCapability[] =
    "ArdiaShell.extensionWindows";

struct AppPlace {
  gfx::Rect frame;
  uint64_t display = 0;
};

class DesktopExtensionWindowsDelegate {
 public:
  virtual bool HostsBrowser(const BrowserWindowInterface* browser) const = 0;
  virtual uint64_t ParentOfBrowser(
      const BrowserWindowInterface* browser) const = 0;
  virtual std::string KeyShownIn(
      const BrowserWindowInterface* browser) const = 0;
  virtual content::WebContents* TabWithKey(const std::string& key) const = 0;
  virtual std::string KeyOfTab(int tab_id) const = 0;
  virtual std::optional<std::string> DesktopNameOf(Profile* profile) const = 0;
  virtual gfx::Rect WindowBounds(uint64_t app_window,
                                 const gfx::Size& described) const = 0;
  virtual AppPlace PlaceInApp(const gfx::Rect& bounds) const {
    return {.frame = bounds};
  }
  virtual uint64_t WindowWithFocus() const { return 0; }
  virtual void EmitToApp(std::string_view topic, base::DictValue payload) = 0;
  virtual BrowserWindowInterface* OpenEmptyPage(uint64_t parent,
                                                Profile* profile) = 0;

 protected:
  ~DesktopExtensionWindowsDelegate() = default;
};

class DesktopExtensionWindows : public extensions::ardia_app_windows::Host {
 public:
  explicit DesktopExtensionWindows(DesktopExtensionWindowsDelegate& delegate);
  DesktopExtensionWindows(const DesktopExtensionWindows&) = delete;
  DesktopExtensionWindows& operator=(const DesktopExtensionWindows&) = delete;
  ~DesktopExtensionWindows() override;

  void Enable();
  std::optional<base::DictValue> HandleWindowOp(const std::string& op,
                                                const base::DictValue& args,
                                                uint64_t app_window);
  void Hosted(BrowserWindowInterface* browser);
  void TabShown(uint64_t app_window, content::WebContents* contents);
  void TabHidden(content::WebContents* contents);
  void KeyBound(const std::string& key);
  void WindowDetached(uint64_t app_window);
  void MembershipChanged();
  void WindowActivated(uint64_t app_window);
  void FocusMoved();
  void TakeActivations();
  void TabPlaced(const std::string& key);
  void StopActivations();
  void DescribeOffer(base::DictValue& offer, content::WebContents* contents);

  bool Hosts(const BrowserWindowInterface* browser) const override;
  uint64_t ParentOf(const BrowserWindowInterface* browser) const override;
  gfx::Rect BoundsOf(uint64_t app_window) const override;
  bool SendMoveTabs(const std::string& request,
                    const std::vector<int>& tabs,
                    uint64_t app_window,
                    int before_tab) override;
  bool SendCreateWindow(const std::string& request,
                        const std::vector<int>& tabs,
                        const std::vector<std::string>& urls,
                        bool focused,
                        const std::string& state,
                        const std::optional<gfx::Rect>& bounds,
                        Profile* profile) override;
  bool SendUpdateWindow(const std::string& request,
                        uint64_t app_window,
                        std::optional<bool> focused,
                        std::optional<std::string> state) override;
  bool SendRemoveWindow(const std::string& request,
                        uint64_t app_window,
                        Profile* profile) override;
  BrowserWindowInterface* OpenEmptyPage(uint64_t app_window,
                                        Profile* profile) override;

 private:
  using Waiting = std::vector<base::OnceClosure>;

  struct Report {
    std::vector<std::string> keys;
    bool focused = false;
    std::string state;
    std::string active;
    size_t pinned = 0;
    gfx::Size size;
  };

  base::DictValue Describe(const base::DictValue& args, uint64_t app_window);
  void ClearOtherFocus(uint64_t app_window);
  void Push(uint64_t app_window, std::vector<std::string> done = {});
  bool Activate(content::WebContents* contents, base::OnceClosure shown);
  void ExpireActivation(uint64_t id);
  static void Answer(Waiting waiting);
  std::optional<base::ListValue> KeysOf(const std::vector<int>& tabs) const;

  raw_ref<DesktopExtensionWindowsDelegate> delegate_;
  std::map<uint64_t, Report> reports_;
  desktop_extension_windows::TabShows<base::OnceClosure> shows_;
  base::WeakPtrFactory<DesktopExtensionWindows> weak_factory_{this};
};

}

#endif
