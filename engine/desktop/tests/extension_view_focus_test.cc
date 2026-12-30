#include <cassert>
#include <map>
#include <string>
#include <string_view>
#include <utility>

namespace base {
using DictValue = std::string;
using Value = DictValue;
}

namespace content {
struct WebContents {
  void Focus() { ++calls; }
  int calls = 0;
};
}

using HWND = int*;
HWND focused = nullptr;
HWND GetFocus() { return focused; }
HWND WindowOfNative(HWND window) { return window; }

namespace ardia::desktop {
struct DesktopExtensionView {
  content::WebContents* contents() const { return page; }
  HWND native_window() const { return window; }
  content::WebContents* page;
  HWND window;
};

base::DictValue ErrorDict(std::string error) { return error; }
base::DictValue OkDict() { return "ok"; }

@@CALL@@
}

using Args = std::map<std::string, std::string>;
std::string Text(const Args& args, const char* key) { return args.at(key); }
std::string StringArg(const Args& args, const char* key) { return args.at(key); }

struct Reply {
  void Run(base::Value value) { assert(result.empty()); result = value; }
  void SendDict(base::DictValue value) { Run(value); }
  std::string result;
};

struct Host {
  struct Entry { ardia::desktop::DesktopExtensionView* view; };
  std::map<std::string, Entry> extension_views_;

  void Call(const Args& args, Reply& reply, bool windows) {
    if (windows) {
@@WINDOWS@@
    } else {
@@LINUX@@
    }
    reply.Run("tab");
  }
};

int main() {
  int popup, other;
  for (bool windows : {false, true}) {
    for (HWND window : {HWND{}, &popup}) {
      for (HWND keyboard : {HWND{}, &popup, &other}) {
        focused = keyboard;
        for (bool extension : {false, true}) {
          for (bool focus : {false, true}) {
            content::WebContents page;
            ardia::desktop::DesktopExtensionView view{&page, window};
            Host host;
            host.extension_views_["popup"] = {&view};
            Reply reply;
            host.Call({{"key", extension ? "popup" : "ordinary"},
                       {"method", focus ? "focus" : "loadUrl"}}, reply, windows);
            assert(reply.result == (!extension ? "tab" : focus ? "ok" : "unsupported"));
            const bool owns_keyboard = window == &popup && keyboard == &popup;
            assert(page.calls == (extension && focus && (!windows || owns_keyboard)));
          }
        }
      }
    }
  }
}
