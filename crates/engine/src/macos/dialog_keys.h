#pragma once

#import <AppKit/AppKit.h>

namespace ardia_dialog_keys {

inline bool gAsking = false;
inline bool gHeldBack = false;

inline NSHashTable<NSWindow *> *PageDialogs() {
  static NSHashTable<NSWindow *> *dialogs = [NSHashTable weakObjectsHashTable];
  return dialogs;
}

inline NSWindow *Dialog() {
  NSWindow *key = NSApp.keyWindow;
  const bool dialog = key.sheetParent || (key && key == NSApp.modalWindow) || [key isKindOfClass:NSSavePanel.class] ||
                      (key && [PageDialogs() containsObject:key]);
  return dialog ? key : nil;
}

inline bool EditsText(NSWindow *dialog) {
  NSResponder *responder = dialog.firstResponder;
  if ([responder isKindOfClass:NSText.class]) return ((NSText *)responder).editable;
  return responder && [NSStringFromClass(responder.class) containsString:@"RemoteView"];
}

inline bool MovesOrDeletesText(NSEvent *event) {
  if (event.type != NSEventTypeKeyDown || event.charactersIgnoringModifiers.length != 1) return false;
  switch ([event.charactersIgnoringModifiers characterAtIndex:0]) {
    case NSLeftArrowFunctionKey:
    case NSRightArrowFunctionKey:
    case NSUpArrowFunctionKey:
    case NSDownArrowFunctionKey:
    case NSHomeFunctionKey:
    case NSEndFunctionKey:
    case NSDeleteFunctionKey:
    case NSDeleteCharacter:
      return true;
    default:
      return false;
  }
}

inline bool ActsOnThePage(NSString *command) {
  return [@[ @"back", @"forward", @"reload", @"forceReload", @"stop", @"closeTab", @"closeWindow" ] containsObject:command ?: @""];
}

inline bool HoldBack(NSString *command) {
  NSWindow *dialog = Dialog();
  if (!gAsking || !dialog || !ActsOnThePage(command)) return false;
  if ([PageDialogs() containsObject:dialog]) {
    gHeldBack = true;
    return true;
  }
  if (![dialog isKindOfClass:NSPanel.class] || [NSStringFromClass(dialog.class) containsString:@"Alert"]) return false;
  gHeldBack = true;
  return true;
}

inline void NotePageDialog(NSWindow *page, NSWindow *from) {
  if (from && from != page && [NSStringFromClass(from.class) hasPrefix:@"NativeWidgetMac"]) [PageDialogs() addObject:from];
}

}

@interface ABMenuBar : NSMenu
@end

@implementation ABMenuBar

- (BOOL)performKeyEquivalent:(NSEvent *)event {
  if (ardia_dialog_keys::MovesOrDeletesText(event) && ardia_dialog_keys::EditsText(ardia_dialog_keys::Dialog())) return NO;
  const bool asking = ardia_dialog_keys::gAsking;
  ardia_dialog_keys::gAsking = true;
  ardia_dialog_keys::gHeldBack = false;
  const BOOL ran = [super performKeyEquivalent:event];
  ardia_dialog_keys::gAsking = asking;
  return ran && !ardia_dialog_keys::gHeldBack;
}

@end
