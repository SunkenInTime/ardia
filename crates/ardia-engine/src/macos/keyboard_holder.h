#pragma once

#import <AppKit/AppKit.h>

namespace ardia_keyboard {

inline NSWindow *QuestionOver(NSWindow *window) {
  NSWindow *question = NSApp.modalWindow;
  return question == window ? nil : question;
}

inline void ShowInFront(NSWindow *window) {
  NSWindow *question = QuestionOver(window);
  [window makeKeyAndOrderFront:nil];
  [question makeKeyAndOrderFront:nil];
}

inline void Give(NSWindow *window) {
  NSWindow *holder = QuestionOver(window) ?: window;
  [holder makeKeyWindow];
}

}
