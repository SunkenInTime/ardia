#include "ardia/linux/ac_linux_pressed_key.h"

#include <utility>

#include "ardia/linux/ac_linux_wayland_host.h"
#include "ui/base/ozone_buildflags.h"
#include "ui/events/event_constants.h"
#include "ui/events/keycodes/dom/dom_code.h"
#include "ui/events/keycodes/dom/dom_key.h"
#include "ui/events/keycodes/dom/keycode_converter.h"
#include "ui/events/ozone/layout/keyboard_layout_engine.h"
#include "ui/events/ozone/layout/keyboard_layout_engine_manager.h"

#if BUILDFLAG(SUPPORTS_OZONE_X11)
#include "ui/events/keycodes/keyboard_code_conversion_x.h"
#include "ui/gfx/x/event.h"
#include "ui/gfx/x/xproto.h"
#endif

namespace ardia {

namespace {

#if BUILDFLAG(SUPPORTS_OZONE_X11)
ui::KeyboardCode X11KeyCode(uint32_t keycode, int event_flags, int layout) {
  int state = (layout & 3) << 13;
  if (event_flags & ui::EF_SHIFT_DOWN) {
    state |= static_cast<int>(x11::KeyButMask::Shift);
  }
  if (event_flags & ui::EF_CONTROL_DOWN) {
    state |= static_cast<int>(x11::KeyButMask::Control);
  }
  if (event_flags & ui::EF_ALT_DOWN) {
    state |= static_cast<int>(x11::KeyButMask::Mod1);
  }
  x11::KeyEvent press{};
  press.opcode = x11::KeyEvent::Press;
  press.detail = static_cast<x11::KeyCode>(keycode);
  press.state = static_cast<x11::KeyButMask>(state);
  return ui::KeyboardCodeFromXKeyEvent(x11::Event(false, std::move(press)));
}
#endif

ui::KeyboardCode LayoutKeyCode(uint32_t keycode, int event_flags) {
  const ui::KeyboardLayoutEngine* layout =
      ui::KeyboardLayoutEngineManager::GetKeyboardLayoutEngine();
  ui::DomKey meaning;
  ui::KeyboardCode code = ui::VKEY_UNKNOWN;
  if (!layout ||
      !layout->Lookup(ui::KeycodeConverter::XkbKeycodeToDomCode(keycode),
                      event_flags, &meaning, &code)) {
    return ui::VKEY_UNKNOWN;
  }
  return code;
}

}

ui::KeyboardCode LinuxPressedKeyCode(uint32_t xkb_keycode,
                                     int event_flags,
                                     int x11_layout) {
#if BUILDFLAG(SUPPORTS_OZONE_X11)
  if (!ardiacore::linux_app::IsRunningOnWayland()) {
    return X11KeyCode(xkb_keycode, event_flags, x11_layout);
  }
#endif
  return LayoutKeyCode(xkb_keycode, event_flags);
}

}
