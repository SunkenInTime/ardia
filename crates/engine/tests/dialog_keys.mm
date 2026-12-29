#import "dialog_keys.h"

#include <cstdio>
#include <cstdlib>
#include <initializer_list>

#define CHECK(condition, what)                                                            \
  do {                                                                                    \
    if (!(condition)) {                                                                   \
      fprintf(stderr, "%s:%d: failed: %s: %s\n", __FILE__, __LINE__, #condition, what);   \
      exit(1);                                                                            \
    }                                                                                     \
  } while (0)

static __strong NSWindow *gKey = nil;
static __strong NSWindow *gModal = nil;
static __strong NSString *gRan = nil;

@interface DialogKeysApplication : NSApplication
@end

@implementation DialogKeysApplication
- (NSWindow *)keyWindow {
  return gKey;
}
- (NSWindow *)modalWindow {
  return gModal;
}
@end

@interface SheetPanel : NSPanel
@property(nonatomic, strong) NSWindow *holder;
@end

@implementation SheetPanel
- (NSWindow *)sheetParent {
  return self.holder;
}
@end

@interface AlertLikeSheet : SheetPanel
@end

@implementation AlertLikeSheet
@end

@interface NativeWidgetMacStandIn : NSWindow
@end

@implementation NativeWidgetMacStandIn
@end

@interface RemoteViewStandIn : NSView
@end

@implementation RemoteViewStandIn
- (BOOL)acceptsFirstResponder {
  return YES;
}
@end

@interface Commands : NSObject
- (void)perform:(NSMenuItem *)item;
@end

@implementation Commands
- (void)perform:(NSMenuItem *)item {
  if (!ardia_dialog_keys::HoldBack(item.representedObject)) gRan = item.representedObject;
}
@end

static NSString *Key(unichar character) { return [NSString stringWithCharacters:&character length:1]; }

static NSEvent *Press(NSString *key, unsigned short code, NSEventModifierFlags modifiers) {
  return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:modifiers timestamp:0
                      windowNumber:gKey.windowNumber context:nil characters:key charactersIgnoringModifiers:key isARepeat:NO keyCode:code];
}

static NSTextView *Fill(NSWindow *window, bool text) {
  window.releasedWhenClosed = NO;
  NSTextField *field = [NSTextField textFieldWithString:@"some words"];
  field.usesSingleLineMode = YES;
  field.frame = NSMakeRect(20, 20, 200, 24);
  [window.contentView addSubview:field];
  if (!text) {
    [window makeFirstResponder:nil];
    return nil;
  }
  [window makeFirstResponder:field];
  NSTextView *editor = (NSTextView *)field.currentEditor;
  CHECK(editor && window.firstResponder == editor, "the field is being edited");
  return editor;
}

template <typename Window>
static Window *Make() {
  return [[Window alloc] initWithContentRect:NSMakeRect(0, 0, 300, 100) styleMask:NSWindowStyleMaskTitled
                                     backing:NSBackingStoreBuffered defer:NO];
}

int main() {
  @autoreleasepool {
    [DialogKeysApplication sharedApplication];
    Commands *commands = [Commands new];
    ABMenuBar *bar = [[ABMenuBar alloc] initWithTitle:@""];
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"Page"];
    [bar addItemWithTitle:@"" action:nil keyEquivalent:@""].submenu = menu;
    struct {
      NSString *command, *key;
      unsigned short code;
      bool moves, page;
    } const keys[] = {
        {@"back", Key(NSLeftArrowFunctionKey), 123, true, true},
        {@"forward", Key(NSRightArrowFunctionKey), 124, true, true},
        {@"custom", Key(NSUpArrowFunctionKey), 126, true, false},
        {@"back", @"[", 33, false, true},
        {@"forward", @"]", 30, false, true},
        {@"reload", @"r", 15, false, true},
        {@"stop", @".", 47, false, true},
        {@"closeTab", @"w", 13, false, true},
        {@"newTab", @"t", 17, false, false},
        {@"quit", @"q", 12, false, false},
    };
    for (const auto &key : keys) {
      NSMenuItem *item = [menu addItemWithTitle:key.command action:@selector(perform:) keyEquivalent:key.key];
      item.target = commands;
      item.representedObject = key.command;
    }
    NSWindow *browser = Make<NSWindow>();
    enum Kind { kBrowser, kSheet, kAlert, kSavePanel, kUtility, kPrintPreview };
    for (Kind kind : {kBrowser, kSheet, kAlert, kSavePanel, kUtility, kPrintPreview}) {
      for (bool text : {false, true}) {
        if (kind == kSavePanel && text) continue;
        NSWindow *window = nil;
        if (kind == kBrowser) window = Make<NSWindow>();
        if (kind == kSheet) window = Make<SheetPanel>();
        if (kind == kAlert) window = Make<AlertLikeSheet>();
        if (kind == kSavePanel) window = [NSSavePanel savePanel];
        if (kind == kUtility) window = Make<NSPanel>();
        if (kind == kPrintPreview) {
          window = Make<NativeWidgetMacStandIn>();
          [ardia_dialog_keys::PageDialogs() addObject:window];
        }
        if ([window isKindOfClass:SheetPanel.class]) ((SheetPanel *)window).holder = browser;
        NSTextView *editor = Fill(window, text);
        gKey = window;
        const bool dialog = kind == kSheet || kind == kAlert || kind == kSavePanel || kind == kPrintPreview;
        for (const auto &key : keys) {
          char what[160];
          snprintf(what, sizeof(what), "window %d, text %d, %s on %d", kind, text, key.command.UTF8String, key.code);
          const bool passes = dialog && ((text && key.moves) || (key.page && kind != kAlert));
          gRan = nil;
          NSEvent *event = Press(key.key, key.code, NSEventModifierFlagCommand);
          const bool taken = [bar performKeyEquivalent:event];
          CHECK(taken == !passes, what);
          CHECK(passes ? gRan == nil : [gRan isEqual:key.command], what);
          if (passes && editor && (key.code == 123 || key.code == 124)) {
            editor.selectedRange = NSMakeRange(5, 0);
            [editor keyDown:event];
            CHECK(editor.selectedRange.location == (key.code == 123 ? 0 : editor.string.length), what);
          }
        }
        gRan = nil;
        [menu performActionForItemAtIndex:0];
        CHECK([gRan isEqual:@"back"], "a click on the menu still works");
      }
    }
    SheetPanel *remote = Make<SheetPanel>();
    remote.holder = browser;
    remote.releasedWhenClosed = NO;
    RemoteViewStandIn *view = [[RemoteViewStandIn alloc] initWithFrame:NSMakeRect(0, 0, 50, 50)];
    [remote.contentView addSubview:view];
    CHECK([remote makeFirstResponder:view] && ardia_dialog_keys::EditsText(remote), "a text field in another process counts as text");
    NSWindow *page = Make<NSWindow>();
    NSWindow *preview = Make<NativeWidgetMacStandIn>();
    NSWindow *popup = Make<NSPanel>();
    for (NSWindow *from : {(NSWindow *)nil, page, preview, popup}) ardia_dialog_keys::NotePageDialog(page, from);
    NSWindow *chromium = Make<NativeWidgetMacStandIn>();
    ardia_dialog_keys::NotePageDialog(chromium, chromium);
    CHECK(![ardia_dialog_keys::PageDialogs() containsObject:chromium], "a page's own window is no dialog");
    CHECK([ardia_dialog_keys::PageDialogs() containsObject:preview] && ![ardia_dialog_keys::PageDialogs() containsObject:popup] &&
              ![ardia_dialog_keys::PageDialogs() containsObject:page], "only the print preview counts as a dialog over the page");
    NSPanel *modal = Make<NSPanel>();
    NSTextView *editor = Fill(modal, true);
    gKey = gModal = modal;
    NSEvent *left = Press(Key(NSLeftArrowFunctionKey), 123, NSEventModifierFlagCommand);
    CHECK(![bar performKeyEquivalent:left], "a modal panel's text field gets its keys");
    editor.editable = NO;
    CHECK(!ardia_dialog_keys::EditsText(modal), "text that can't be edited has no use for them");
    gKey = gModal = nil;
    gRan = nil;
    CHECK([bar performKeyEquivalent:left] && [gRan isEqual:@"back"], "without a key window nothing changes");
  }
  return 0;
}
