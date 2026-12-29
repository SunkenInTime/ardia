#ifndef ARDIA_LINUX_AC_LINUX_PRESSED_KEY_H_
#define ARDIA_LINUX_AC_LINUX_PRESSED_KEY_H_

#include <cstdint>

#include "ui/events/keycodes/keyboard_codes.h"

namespace ardia {

ui::KeyboardCode LinuxPressedKeyCode(uint32_t xkb_keycode,
                                     int event_flags,
                                     int x11_layout);

}

#endif
