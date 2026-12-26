#ifndef ARDIA_DESKTOP_AC_DESKTOP_PAGE_KEYS_H_
#define ARDIA_DESKTOP_AC_DESKTOP_PAGE_KEYS_H_

namespace ardia::desktop_keys {

inline constexpr char kUnhandledEscapeCapability[] = "tab.unhandledEscape";
inline constexpr const char* kPageKeyCapabilities[] = {"tab.unhandledEscape"};
inline constexpr char kCommandEvent[] = "command";
inline constexpr char kEscapeCommand[] = "escape";
inline constexpr int kEscapeKeyCode = 0x1B;

struct PageKey {
  bool raw_key_down = false;
  int key_code = 0;
  bool control = false;
  bool alt = false;
  bool meta = false;
};

constexpr bool IsUnhandledEscape(const PageKey& key) {
  return key.raw_key_down && key.key_code == kEscapeKeyCode && !key.control && !key.alt && !key.meta;
}

struct PageKeyDown {
  int key_code = 0;
  bool repeat = false;
  bool character = false;
};

constexpr bool IsModifierOrLockKey(int key_code) {
  constexpr int kShift = 0x10, kMenu = 0x12, kCapital = 0x14, kLeftWin = 0x5B, kRightWin = 0x5C;
  constexpr int kNumLock = 0x90, kScrollLock = 0x91, kLeftShift = 0xA0, kRightMenu = 0xA5, kAltGr = 0xE1;
  return (key_code >= kShift && key_code <= kMenu) || key_code == kCapital || key_code == kLeftWin ||
         key_code == kRightWin || key_code == kNumLock || key_code == kScrollLock ||
         (key_code >= kLeftShift && key_code <= kRightMenu) || key_code == kAltGr;
}

constexpr bool KeyPressesPage(const PageKeyDown& key) {
  return key.key_code > 0 && !key.repeat && !key.character && !IsModifierOrLockKey(key.key_code);
}

constexpr bool PageTakesEscape(bool bound, bool presented, bool pane_visible) {
  return bound && presented && pane_visible;
}

}

#endif
