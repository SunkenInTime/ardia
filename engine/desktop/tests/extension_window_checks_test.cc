#include <cassert>
#include <map>
#include <optional>
#include <vector>

namespace extension_misc { constexpr int kCurrentWindowId = -2; }
namespace content { struct WebContents {}; }
struct Profile { Profile* get() const { return const_cast<Profile*>(this); } };
struct ExtensionFunction { std::optional<int> current; };

Profile regular;
Profile private_one;
content::WebContents page;

struct Contents {
  explicit operator bool() const { return true; }
  content::WebContents* get() const { return &page; }
};
struct WindowRecord { int id; const Profile& profile; std::vector<int> tabs; };
struct Model {
  const WindowRecord* Find(int id) const {
    for (const WindowRecord& window : windows) {
      if (window.id == id) return &window;
    }
    return nullptr;
  }
  std::vector<WindowRecord> windows{{1, regular, {10, 11}}, {2, regular, {}}, {3, regular, {30}}, {9, private_one, {90}}};
  std::map<int, Contents> contents{{10, {}}, {11, {}}, {30, {}}, {90, {}}};
};
struct Registry { const Model& Current() { return model; } Model model; };
Registry& TheRegistry() { static Registry registry; return registry; }
bool Active() { return true; }
bool VisibleTo(ExtensionFunction*, const Profile* profile) { return profile == &regular; }
std::optional<int> CurrentWindowId(ExtensionFunction* function) { return function->current; }

@@CHECKS@@

int main() {
  constexpr int kCurrent = extension_misc::kCurrentWindowId;
  ExtensionFunction in_full{1}, in_empty{2}, nowhere{std::nullopt};

  assert(SeenWindowId(&in_full, kCurrent) == 1 && SeenWindowId(&in_empty, kCurrent) == 2);
  assert(!SeenWindowId(&nowhere, kCurrent) && !SeenWindowId(&in_full, 9) && !SeenWindowId(&in_full, 404));
  assert(HasNoWebTab(&in_full, 2) && HasNoWebTab(&in_empty, kCurrent));
  for (int window : {kCurrent, 1, 3, 9, 404}) assert(!HasNoWebTab(&in_full, window));
  assert(!HasNoWebTab(&nowhere, kCurrent));
}
