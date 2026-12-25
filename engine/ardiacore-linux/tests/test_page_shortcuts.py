import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from support import DESKTOP, LINUX, REPO, ROOT, SOURCE


class PageShortcutsTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.directory = tempfile.TemporaryDirectory(prefix='ardia-page-shortcuts-')
        cls.binary = Path(cls.directory.name) / 'page-shortcuts'
        subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++20', '-Wall', '-Wextra', '-Werror', '-g',
                        '-fsanitize=address,undefined', '-fno-omit-frame-pointer', '-I', str(SOURCE),
                        str(ROOT / 'tests/page_shortcuts_test.cc'), '-o', str(cls.binary)],
                       check=True, text=True, timeout=120)

    @classmethod
    def tearDownClass(cls):
        cls.directory.cleanup()

    def run_case(self, name):
        result = subprocess.run([str(self.binary), name], text=True, timeout=10, capture_output=True,
                                env={**os.environ, 'UBSAN_OPTIONS': 'halt_on_error=1'})
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_keys_with_ctrl_alt_or_super_are_offered_to_ardia(self):
        self.run_case('modified')

    def test_plain_typing_never_leaves_the_page(self):
        self.run_case('typing')

    def test_modifier_presses_and_ime_keys_stay_with_the_page(self):
        self.run_case('modifiers')

    def test_altgr_combinations_type_into_the_page(self):
        self.run_case('altgr')

    def test_modifier_releases_reach_ardia_without_ever_being_taken(self):
        self.run_case('releases')

    def test_focused_docked_devtools_keeps_ctrl_shift_c_and_nothing_else(self):
        self.run_case('devtools')

    def test_the_host_asks_before_chromium_or_the_page_sees_the_key(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        start = host[host.index('bool StartLibrary('):host.index('void StopLibrary(')]
        self.assertLess(start.index('TheLifecycle().FinishStart(true);'), start.index('WatchPageShortcuts(true);'))
        stop = host[host.index('void StopLibrary('):host.index('void WatchPageShortcuts(')]
        self.assertIn('WatchPageShortcuts(false);', stop)
        watch = host[host.index('void WatchPageShortcuts('):host.index('void StopWatchingBrowsers(')]
        self.assertIn('env->AddPreTargetHandler(&page_shortcuts_,\n                               ui::EventTarget::Priority::kSystem);', watch)
        self.assertIn('env->RemovePreTargetHandler(&page_shortcuts_);', watch)
        self.assertIn('TheHost().OfferPageShortcut(event);', host)

    def test_only_a_yes_from_the_app_takes_the_key(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        offer = host[host.index('void OfferPageShortcut('):host.index('bool TakesOpenUrls(')]
        self.assertIn('const bool released = event->type() == ui::EventType::kKeyReleased;', offer)
        self.assertIn('event->type() != ui::EventType::kKeyPressed && !released', offer)
        self.assertIn('.altgr = event->IsAltGrDown(),', offer)
        release = offer[offer.index('if (ReportsModifierRelease(press)) {'):offer.index('if (!AsksAppForPageShortcut(press)) {')]
        self.assertIn('"up"));\n        return;', release)
        self.assertNotIn('StopPropagation', release)
        self.assertIn('native->Contains(target)', offer)
        self.assertIn('DevToolsWindow::GetInTabWebContents(contents, nullptr)', offer)
        self.assertIn('devtools->GetNativeView()->Contains(target)', offer)
        self.assertIn('if (!AsksAppForPageShortcut(press)) {', offer)
        asked = offer.index('AskKeyQuestion("preHandleKey", hosted.parent, contents,')
        self.assertLess(asked, offer.index('event->StopPropagation();'))
        self.assertEqual(offer.count('StopPropagation'), 1)

    def test_both_key_questions_share_one_event_shape(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        unhandled = host[host.index('bool HandleUnhandledKey('):host.index('bool AskKeyQuestion(')]
        self.assertIn('return AskKeyQuestion("handleKey", hosted->second.parent, contents,\n                          KeyEventDict(event, kind));', unhandled)
        self.assertIn('using ardia::desktop::KeyEventDict;', host)
        api = (DESKTOP / 'ac_desktop_engine_api.cc').read_text()
        self.assertEqual(api.count('key_event.Set("charactersIgnoringModifiers"'), 1)

    def test_a_key_the_page_left_alone_with_altgr_never_reaches_ardia(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        unhandled = host[host.index('bool HandleUnhandledKey('):host.index('bool AskKeyQuestion(')]
        guard = unhandled.index('if (event.GetModifiers() & blink::WebInputEvent::kAltGrKey) {\n      return false;')
        self.assertLess(guard, unhandled.index('AskKeyQuestion("handleKey"'))

    def test_unclaimed_page_shortcuts_reach_extension_keybindings_and_bridge_action_shortcuts(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        self.assertIn('#include "ardia/linux/ac_linux_extension_keybindings.h"', host)
        self.assertIn('#include "ui/base/accelerators/accelerator.h"', host)
        hosted_struct = host[host.index('struct HostedBrowser {'):host.index('struct HostedExtensionView {')]
        self.assertIn('std::unique_ptr<ardia::LinuxExtensionKeybindings> extension_keybindings;', hosted_struct)
        offer = host[host.index('void OfferPageShortcut('):host.index('bool TakesOpenUrls(')]
        asked = offer.index('AskKeyQuestion("preHandleKey", hosted.parent, contents,')
        self.assertIn('"down")) ||\n          ExtensionShortcutPressed(\n              browser, hosted, contents,\n              ui::Accelerator(event->key_code(), event->flags()))) {\n        event->StopPropagation();', offer[asked:])
        pressed = host[host.index('bool ExtensionShortcutPressed('):host.index('struct HostedExtensionView {')]
        self.assertIn('if (browser->GetTabStripModel()->GetActiveWebContents() != shown) {\n      return false;', pressed)
        self.assertIn('std::make_unique<ardia::LinuxExtensionKeybindings>(', pressed)
        self.assertIn('&LinuxAppHost::DispatchExtensionActionShortcut', pressed)
        self.assertIn('hosted.extension_keybindings->Handle(accelerator, false);', pressed)
        offered = pressed[pressed.index('bool RunExtensionShortcutFor('):]
        self.assertIn('hosted.parent == window_handle && hosted.shown == tab', offered)
        self.assertIn('ExtensionShortcutPressed(browser, hosted, FindTab(tab),', offered)
        dispatch = host[host.index('bool DispatchExtensionActionShortcut('):host.index('bool ExtensionShortcutPressed(')]
        self.assertIn('payload.Set("extensionId", extension_id);', dispatch)
        self.assertIn('question.Set("question", "extensionActionShortcut");', dispatch)
        self.assertIn('question.Set("tab", observer->key());', dispatch)
        self.assertIn('question.Set("payload", payload.Clone());', dispatch)
        self.assertIn('AskQuestion(question)', dispatch)
        refused = dispatch.index('if (!answer || !answer->is_bool() || !answer->GetBool()) {\n      return false;')
        self.assertLess(refused, dispatch.index('Emit("bridge"'))
        self.assertIn('event.Set("event", "extensionActionShortcut");', dispatch)
        self.assertIn('event.Set("key", observer->key());', dispatch)
        self.assertIn('event.Set("shortcut", std::move(payload));', dispatch)
        self.assertIn('Emit("bridge", std::move(event));', dispatch)
        bridge_event = (REPO / 'crates/ardia-engine/src/bridge_event.rs').read_text()
        self.assertIn('"extensionActionShortcut" => EngineEvent::ExtensionActionShortcut {', bridge_event)
        self.assertIn('shortcut: object(event, "shortcut")', bridge_event)


if __name__ == '__main__':
    unittest.main()
