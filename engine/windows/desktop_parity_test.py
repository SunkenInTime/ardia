#!/usr/bin/env python3
import pathlib
import re
import shutil
import subprocess
import unittest

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[1]
WIN = HERE / 'src/ardia/win'
DESKTOP = REPO / 'engine/desktop/src/ardia/desktop'
LINUX_HOST = REPO / 'engine/linux/src/ardia/linux/ac_linux_app_host.cc'
RULE = REPO / 'tools/lint-rules/rules/desktop-host-reimplements-shared-op.yml'
LAYER = REPO / 'engine/chromium/src/chrome/browser/ardia'
SERIES = REPO / 'engine/patches/series'

EXTENSION_WINDOWS_PATCHES = {'chromium-extension-app-windows.patch': 40, 'chromium-extension-tab-activation.patch': 1}
WINDOWS_ONLY_WINDOW_OPS = {
    'pageInFront': 'only the Windows host keeps every visible page in its own Browser, so only it must hear which is in front',
}
WINDOWS_ONLY_REGISTRY_CALLS = {
    'WindowActivated': 'Windows may switch away from an owner or its page before the posted focus update runs',
    'FocusMoved': 'only on Windows is a page a top-level window that takes activation from the app window that owns it',
}
LINUX_ONLY_ENGINE_OPS = {
    'askBeforeTerminating': 'Windows has no quit confirmation gate yet (#6646); it is a prompt op',
    'answerTerminate': 'answers the askBeforeTerminating prompt, so it lands with that gate (#6646)',
    'writeConcealedClipboardText': 'the Windows app marks and writes the recovery words itself, without the engine',
    'writeClipboardImage': 'hosted Wayland sends images through Chromium while GPUI writes directly to the Windows clipboard (#12565)',
}
LINUX_ONLY_ENGINE_HOOKS = {
    'set_pip_close_pauses_video': 'Windows does not build pip/ac_pip_window.cc, which owns the switch (#8567)',
}
LINUX_ONLY_TAB_HOOKS = {
    'focus': 'Windows answers tab.call focus in Host::CallTab, where GiveKeyboard owns the HWND focus dance',
    'native_view': 'the Windows host places page HWNDs itself; a handed-out handle made the app embed it too (#6646)',
    'notify_zoom_without_change': 'Linux re-sends zoomChanged when a zoom step lands on the same level',
}
WINDOWS_ONLY_TAB_HOOKS = {
    'evaluate_requires_live_frame': 'Linux keeps the default and refuses a script when the page has no live frame',
    'execute_javascript': 'Linux runs the shared fallback, a script in an isolated world with an ok answer',
    'navigation_entries_display_urls': 'Linux keeps the default and lists the addresses a person would see',
    'set_frozen': 'Linux runs the shared fallback, which freezes the page through its WebContents',
    'stop_finding_clear_selection': 'Linux keeps the default and clears the selection when finding ends',
}
DESKTOP_EXTENSION_HOOK_GAPS = {
    'g_ardia_extension_installed': "the desktop hosts keep Chromium's own install confirmation, which anchors to their Views",
}
BANNED_IN_HOSTS = ('ui::ScopedClipboardWriter', 'ui::Clipboard::GetForCurrentThread',
                   'TemplateURLServiceFactory::GetForProfile')


def strip_comments(text):
    return re.sub(r'//[^\n]*|/\*.*?\*/', '', text, flags=re.S)


def body(text, signature):
    match = re.search(signature, text)
    if not match:
        raise AssertionError(f'cannot find {signature}')
    start = text.index('{', match.end() - 1)
    depth = 0
    for at in range(start, len(text)):
        if text[at] == '{':
            depth += 1
        elif text[at] == '}':
            depth -= 1
            if depth == 0:
                return text[start + 1:at]
    raise AssertionError(f'unbalanced body for {signature}')


def compared(text, var):
    return set(re.findall(rf'\b{var}\s*==\s*"([A-Za-z0-9_]+)"', text))


def assigned_hooks(text):
    return set(re.findall(r'\bhooks\.([a-z0-9_]+)\s*=', text))


class DesktopHostParityTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.linux = strip_comments(LINUX_HOST.read_text())
        cls.win_host = strip_comments((WIN / 'host.cc').read_text())
        cls.win_tabs = strip_comments((WIN / 'tab_calls.cc').read_text())
        cls.win_profile_ops = strip_comments((WIN / 'profile_ops.cc').read_text())
        tab_calls = strip_comments((DESKTOP / 'ac_desktop_tab_calls.cc').read_text())
        cls.shared = {
            'window': compared(body(strip_comments((DESKTOP / 'ac_desktop_window_ops.cc').read_text()),
                                    r'std::optional<base::Value> DispatchDesktopWindowOp\('), 'op'),
            'engine': compared(body(strip_comments((DESKTOP / 'ac_desktop_engine_ops.cc').read_text()),
                                    r'std::optional<base::Value> DispatchDesktopEngineOp\('), 'op'),
            'tab': compared(body(tab_calls, r'bool DispatchDesktopTabOp\('), 'op'),
        }
        cls.host_core = strip_comments((DESKTOP / 'ac_desktop_host_core.cc').read_text())

    def linux_dispatch(self, kind):
        return body(self.linux, rf'void Dispatch{kind}Op\(')

    def win_dispatch(self, kind):
        return body(self.win_host, rf'void Host::Dispatch{kind}Op\(')

    def test_both_hosts_fall_through_to_every_shared_dispatcher(self):
        for host, window, engine, refusal in (
            ('linux', self.linux_dispatch('Window'), self.linux_dispatch('Engine'), 'reply.SendError("unsupported")'),
            ('windows', self.win_dispatch('Window'), self.win_dispatch('Engine'), 'Error("unsupported")'),
        ):
            with self.subTest(host=host):
                self.assertLess(window.index('ardia::desktop::DispatchDesktopWindowOp('), window.index(refusal))
                self.assertLess(engine.index('ardia::desktop::DispatchDesktopEngineOp('), engine.index(refusal))
        self.assertIn('ardia::desktop::DispatchDesktopTabOp(', self.linux_dispatch('Tab'))
        self.assertIn('CallTabOp(', self.win_dispatch('Tab'))
        self.assertIn('ardia::desktop::DispatchDesktopTabOp(', body(self.win_tabs, r'bool CallTabOp\('))
        self.assertIn('ardia::desktop::DispatchDesktopProfileOp(', body(self.linux, r'void DispatchProfileOp\('))
        self.assertIn('ardia::desktop::DispatchDesktopProfileOp(', body(self.win_profile_ops, r'void RunProfileOp\('))

    def test_no_host_reimplements_an_op_the_shared_handler_owns(self):
        shared = set().union(*self.shared.values())
        for host, source, prefix in (('linux', self.linux, ''), ('windows', self.win_host, 'Host::')):
            for kind in ('Window', 'Engine', 'Tab'):
                with self.subTest(host=host, kind=kind):
                    local = compared(body(source, rf'void {prefix}Dispatch{kind}Op\('), 'op')
                    self.assertEqual(sorted(local & shared), [])
        for name, source in (('ac_linux_app_host.cc', self.linux), ('host.cc', self.win_host),
                             ('tab_calls.cc', self.win_tabs)):
            for banned in BANNED_IN_HOSTS:
                with self.subTest(file=name, banned=banned):
                    self.assertNotIn(banned, source)

    def test_hosts_keep_the_same_local_ops_apart_from_documented_gaps(self):
        linux_window = compared(self.linux_dispatch('Window'), 'op')
        win_window = compared(self.win_dispatch('Window'), 'op')
        self.assertEqual(sorted(linux_window - win_window), [])
        self.assertEqual(sorted(win_window - linux_window), sorted(WINDOWS_ONLY_WINDOW_OPS))
        linux_engine = compared(self.linux_dispatch('Engine'), 'op')
        win_engine = compared(self.win_dispatch('Engine'), 'op')
        self.assertEqual(sorted(win_engine - linux_engine), [])
        self.assertEqual(sorted(linux_engine - win_engine), sorted(LINUX_ONLY_ENGINE_OPS))
        for op, reason in LINUX_ONLY_ENGINE_OPS.items():
            self.assertNotIn(op, self.shared['engine'], f'{op} moved into the shared handler; drop its gap entry')
            self.assertGreaterEqual(len(reason), 20)

    def test_both_hosts_tell_the_extension_windows_registry_everything(self):
        header = strip_comments((DESKTOP / 'ac_desktop_extension_windows.h').read_text())
        public = body(header, r'class DesktopExtensionWindows : ').split('private:')[0]
        told = {name for name, tail in re.findall(r'^  (?:void|std::optional<base::DictValue>) (\w+)\(([^;]*);', public, re.M)
                if 'override' not in tail}
        self.assertGreaterEqual(len(told), 9)
        for name, source in (('linux', self.linux), ('windows', self.win_host)):
            called = set(re.findall(r'\bextension_windows_\.(\w+)\(', source))
            with self.subTest(host=name):
                self.assertEqual(sorted(told - called), sorted(WINDOWS_ONLY_REGISTRY_CALLS) if name == 'linux' else [])
                self.assertIn('ardia::desktop::kExtensionWindowsCapability', source)

    def test_a_minimized_windows_saved_place_becomes_a_place_on_the_screen(self):
        bounds = body(self.win_host, r'gfx::Rect Host::WindowBounds\(')
        shift = r'OffsetRect\(&place, monitor\.rcWork\.left - monitor\.rcMonitor\.left,\s*monitor\.rcWork\.top - monitor\.rcMonitor\.top\)'
        self.assertRegex(bounds, r'place = placement\.rcNormalPosition;[^}]*' + shift)
        self.assertEqual(self.win_host.count('rcNormalPosition'), 1)

    def test_a_place_an_extension_asks_for_leaves_out_the_invisible_border(self):
        frame = body(self.win_host, r'AppPlace Host::PlaceInApp\(')
        self.assertLess(frame.index('DIPToScreenRect(nullptr, bounds)'), frame.index('InsideBorder('))
        self.assertIn('MonitorFromRect(&asked, MONITOR_DEFAULTTONEAREST)', frame)
        self.assertEqual(re.findall(r'GetSystemMetricsForMonitor\(monitor, (\w+)\)', frame),
                         ['SM_CXPADDEDBORDER', 'SM_CXSIZEFRAME', 'SM_CYSIZEFRAME'])
        self.assertRegex(frame, r'place\.height\(\)\}, 2 \* side, bottom\)')
        for open_window in ('attached_windows_', 'GetWindowRect', 'GetClientRect'):
            self.assertNotIn(open_window, frame)
        self.assertRegex(frame, r'MonitorFromRect\(&opens, MONITOR_DEFAULTTONEAREST\);\s+'
                                r'const float scale = screen->GetScaleFactorForMonitor\(monitor\);')
        self.assertRegex(frame, r'ScaleToRoundedRect\(frame, 1\.0f / scale\),\s+\.display =\s[^;]*\(monitor\)')
        self.assertNotIn('device_scale_factor', frame)

    def test_the_extension_windows_patch_is_live_on_every_system_that_applies_it(self):
        accepted = (HERE / 'accepted-patches.txt').read_text().split()
        for name, least in EXTENSION_WINDOWS_PATCHES.items():
            with self.subTest(patch=name):
                gates = re.findall(r'^\+\s*(?:#if|if) .*\b(?:IS_LINUX|is_linux)\b.*$', (REPO / 'engine/patches' / name).read_text(), re.M)
                self.assertGreaterEqual(len(gates), least)
                self.assertEqual([gate for gate in gates if 'IS_WIN' not in gate and 'is_win' not in gate], [])
                self.assertIn(name, accepted)

    def test_windows_sets_the_split_view_preference_before_it_makes_a_window(self):
        page = body(self.win_host, r'Browser\* Host::NewPage\(')
        self.assertLess(page.index('SetBoolean(prefs::kSplitViewDragAndDropEnabled, false)'),
                        page.index('core_.CreateHostedBrowser('))
        self.assertEqual(self.win_host.count('CreateHostedBrowser('), 1)

    def test_every_windows_method_that_opens_a_page_or_loads_a_profile_refuses_first_while_ardia_is_quitting(self):
        methods = re.findall(r'^[^\s#}].*?\bHost::(\w+)\([^;{}]*\)[^;{}]*\{\n(.*?)^\}\n', self.win_host, re.S | re.M)
        opening = {name: code for name, code in methods
                   if re.search(r'\bOpenNewTab\(|DesktopExtensionView::Open\(|WebContents::Create\(', code)}
        self.assertEqual(sorted(opening), ['CreateTabInProfile', 'FinishOpenExtensionView'])
        for name, code in opening.items():
            with self.subTest(method=name):
                self.assertRegex(code, r'^  if \(IsQuitting\(\)\) \{\n[^{}]*Error\("Ardia is quitting"\)[^{}]*return;\n  \}\n')
        loading = {name: code for name, code in methods if re.search(r'(?<!::)\bWithProfile\(', code)}
        self.assertEqual(sorted(loading), ['CreateTab'])
        for name, code in loading.items():
            with self.subTest(method=name):
                self.assertRegex(code.split('WithProfile(')[0],
                                 r'\n  if \(IsQuitting\(\)\) \{\n[^{}]*Error\("Ardia is quitting"\)[^{}]*return;\n  \}\n')
        self.assertIn('hooks.is_shutting_down = base::BindRepeating(&IsQuitting);',
                      body(self.win_host, r'DesktopWindowOpHooks Host::WindowOpHooks\(\)'))
        self.assertNotIn('CreateBrowserWindow(', self.win_host)

    def test_windows_wires_every_hook_linux_wires(self):
        self.assertIn('DispatchDesktopEngineOp(op, args, EngineOpHooks())', self.linux_dispatch('Engine'))
        linux_engine = assigned_hooks(body(self.linux, r'DesktopEngineOpHooks EngineOpHooks\(\)'))
        self.assertIn('ardia::desktop::DesktopEngineOpHooks())', self.win_dispatch('Engine'))
        self.assertEqual(sorted(linux_engine), sorted(LINUX_ONLY_ENGINE_HOOKS))
        linux_window = assigned_hooks(body(self.linux, r'DesktopWindowOpHooks WindowOpHooks\(\)'))
        win_window = assigned_hooks(body(self.win_host, r'DesktopWindowOpHooks Host::WindowOpHooks\(\)'))
        self.assertEqual(sorted(linux_window - win_window), [])
        linux_tabs = assigned_hooks(body(self.linux, r'DesktopTabCallHooks TabCallHooks\(\)'))
        win_tabs = assigned_hooks(body(self.win_tabs, r'DesktopTabCallHooks BuildTabCallHooks\('))
        self.assertEqual(sorted(linux_tabs - win_tabs), sorted(LINUX_ONLY_TAB_HOOKS))
        self.assertEqual(sorted(win_tabs - linux_tabs), sorted(WINDOWS_ONLY_TAB_HOOKS))
        self.assertIn('kept_awake', linux_tabs & win_tabs)
        self.assertNotIn('discard', linux_tabs | win_tabs)

    def test_both_hosts_own_the_extension_install_prompt_for_their_lifetime(self):
        for host, start, stop in (
            ('linux', body(self.linux, r'bool StartLibrary\('), self.linux),
            ('windows', body(self.win_host, r'void Host::Start\(\)'), body(self.win_host, r'void Host::Stop\(\)')),
        ):
            with self.subTest(host=host):
                self.assertIn('ardia::desktop::InstallDesktopExtensionInstallPrompt(', start)
                self.assertIn('Emit("bridge", std::move(event));', start)
                self.assertIn('ardia::desktop::UninstallDesktopExtensionInstallPrompt();', stop)

    def test_every_extension_hook_of_the_mac_app_is_owned_by_both_desktop_hosts(self):
        declared = set(re.findall(r'\(\*(g_ardia_\w+)\)', (REPO / 'engine/core/src/ardia/core/ac_hooks.h').read_text()))
        installs = r'\b(g_ardia_\w+)\s*=(?!=)'
        mac = set()
        for path in (REPO / 'engine/core/src/ardia/core').glob('*.mm'):
            mac |= set(re.findall(installs, strip_comments(path.read_text())))
        wanted = {name for name in declared & mac if 'extension' in name or 'action_popup' in name or 'hidden_from' in name}
        self.assertIn('g_ardia_hidden_from_sharing', wanted)
        self.assertIn('g_ardia_extension_side_panel', wanted)
        shared = strip_comments(''.join((DESKTOP / name).read_text() for name in (
            'ac_desktop_engine_ops.cc', 'ac_desktop_extension_requests.cc')))
        for host, start, stop in (
            ('linux', body(self.linux, r'bool StartLibrary\('), body(self.linux, r'void StopLibrary\(')),
            ('windows', body(self.win_host, r'void Host::Start\(\)'), body(self.win_host, r'void Host::Stop\(\)')),
        ):
            owned = set(re.findall(installs, start))
            for name in re.findall(r'ardia::desktop::Install(DesktopExtension\w+)\(', start):
                self.assertIn(f'ardia::desktop::Uninstall{name}();', stop, f'{host} never lets go of {name}')
                owned |= set(re.findall(installs, body(shared, rf'void Install{name}\(')))
            with self.subTest(host=host):
                self.assertEqual(sorted(wanted - owned), sorted(DESKTOP_EXTENSION_HOOK_GAPS))
        for name, reason in DESKTOP_EXTENSION_HOOK_GAPS.items():
            self.assertGreaterEqual(len(reason), 20, name)

    def test_both_hosts_answer_extension_popups_for_their_lifetime(self):
        self.assertIn('ardia::desktop::InstallDesktopExtensionRequests(', body(self.linux, r'bool StartLibrary\('))
        self.assertIn('ardia::desktop::InstallDesktopExtensionRequests(', body(self.win_host, r'void Host::Start\(\)'))
        for host, source in (('linux', self.linux), ('windows', self.win_host)):
            with self.subTest(host=host):
                self.assertEqual(source.count('UninstallDesktopExtensionRequests();'),
                                 source.count('UninstallDesktopExtensionInstallPrompt();'))
                self.assertIn('args.FindInt("request").value_or(0)', source)
                self.assertIn('options.popup_request = popup_request;', source)
                moved = 'ardia::desktop::EndExtensionPopupOfMovedTab('
                for start in (r'DetachWindow\((?:uint64_t|HWND) \w+\) \{', r'base::DictValue (?:Host::)?ShowTab\('):
                    placed = body(source, start)
                    self.assertGreater(placed.index(moved), placed.index('hosted.parent = '))
        self.assertIn('return TheHost().ParentOfBrowser(browser);', body(self.linux, r'bool StartLibrary\('))
        self.assertIn('return ParentId(entry.second.parent);', body(self.win_host, r'void Host::Start\(\)'))
        self.assertIn('InstallDesktopExtensionRequests(\n        emit_bridge, ask, [](',
                      body(self.linux, r'bool StartLibrary\('))
        self.assertRegex(body(self.win_host, r'void Host::Start\(\)'),
                         r'InstallDesktopExtensionRequests\([^}]*\}\),\s*base::BindRepeating\(&AskQuestion\),')
        placed = body(self.linux, r'bool PlaceTabInParent\(')
        self.assertRegex(placed, r'second\.parent = parent;[^}]*EndExtensionPopupOfMovedTab\(from\);\s*return true;')
        requests = (DESKTOP / 'ac_desktop_extension_requests.cc').read_text()
        self.assertRegex(body(requests, r'void EndExtensionPopupOfMovedTab\('),
                         r'Requests\(\)\.Move\(page->key\(\), browser, g_window_of\(browser\)\)[^}]*'
                         r'EndExtensionPopup\(moved\);')
        self.assertRegex(body(requests, r'void EndExtensionPopup\(int request\) \{'),
                         r'close = std::move\(Wait\(\)->close_popup\);\s*AnswerExtensionPopup\(request, nullptr\);\s*'
                         r'if \(close\) \{\s*std::move\(close\)\.Run\(\);')
        self.assertRegex(body(requests, r'void EndExtensionPopupOfClosedTab\('),
                         r'closed = Requests\(\)\.RequestOf\(key\)\) \{\s*EndExtensionPopup\(closed\);')
        core = (DESKTOP / 'ac_desktop_host_core.cc').read_text()
        for closing, key in ((r'DesktopHostCore::CloseTab\(', 'key'),
                             (r'void DesktopHostCore::ForceCloseBrowser\(', r'observer->key\(\)')):
            closed = body(core, closing)
            released = re.findall(r'observer->ReleaseKey\(', closed)
            self.assertTrue(released)
            self.assertEqual(len(re.findall(
                rf'EndExtensionPopupOfClosedTab\({key}\);\s*(?:if \(observer\) \{{\s*)?'
                r'(?:observer->set_closed_by_host\(\);\s*)?observer->ReleaseKey\(', closed)), len(released))
        wait = body(requests, r'class PopupWait ')
        self.assertRegex(wait, r'tab_inserted_\(tab->RegisterDidInsert\([^}]*EndExtensionPopupOfMovedTab\(\s*'
                               r'inserted->GetBrowserWindowInterface\(\)\);')
        self.assertRegex(wait, r'tab_deleted_\(tab->RegisterWillDetach\([^}]*DetachReason::kDelete\) \{\s*'
                               r'EndExtensionPopup\(ended\);')
        self.assertRegex(wait, r'void OnBrowserClosed\([^}]*EndExtensionPopup\(request_\);')
        self.assertRegex(body(requests, r'OpenActionPopup\('),
                         r'close =\s*Wait\(\) \? std::move\(Wait\(\)->close_popup\) : base::OnceClosure\(\);\s*'
                         r'Wait\(\) = std::make_unique<PopupWait>\(\*request, tab\);[\s\S]*'
                         r'if \(close\) \{\s*std::move\(close\)\.Run\(\);')
        self.assertIn('g_window_of(&browser)', body(requests, r'OpenActionPopup\('))
        self.assertRegex(body(requests, r'OpenActionPopup\('),
                         r'taken = Ask\(\)\.Run\([^;]*"extensionActionPopup"[^;]*\.Set\("tab", key\)[^;]*'
                         r'\.Set\("extensionId", extension\.id\(\)\)\)\);\s*if \(taken != "true"\) \{\s*'
                         r'return std::nullopt;\s*\}[^}]*Requests\(\)\.Begin\(')
        self.assertIn('g_window_of(browser)', body(requests, r'bool IsExtensionPopupWaiting\('))
        view = (DESKTOP / 'ac_desktop_extension_view.cc').read_text()
        opened = body(view, r'DesktopExtensionView::Open\(')
        self.assertLess(opened.index('!IsExtensionPopupWaiting('), opened.index('CreatePopupHost('))
        self.assertLess(opened.index('view->popup_request_ = options.popup_request;'), opened.index('CreateRendererSoon()'))
        failed = 'AnswerExtensionPopup(popup_request_, nullptr);'
        for ending in (r'DesktopExtensionView::~DesktopExtensionView\(\)', r'void DesktopExtensionView::CloseSoon\(\)'):
            self.assertIn(failed, body(view, ending))
        self.assertRegex(opened, r'CloseExtensionPopupIfTabMoves\(\s*options\.popup_request,\s*'
                                 r'base::BindOnce\(&DesktopExtensionView::CloseSoon,\s*view->weak_factory_')
        self.assertNotIn('RegisterWillDetach', view)
        self.assertIn('AnswerPopupRequest();', body(view, r'void DesktopExtensionView::OnLoaded\(\)'))
        self.assertRegex(body(view, r'void DesktopExtensionView::TakenByApp\(\)'),
                         r'taken_by_app_ = true;\s*AnswerPopupRequest\(\);')
        self.assertRegex(body(view, r'void DesktopExtensionView::AnswerPopupRequest\(\)'),
                         r'const bool drawn =\s*'
                         r'host_->IsRendererLive\(\) && host_->document_element_available\(\);\s*'
                         r'if \(PopupRequestIsOver\(host_->has_loaded_once\(\), drawn, taken_by_app_\)\) \{\s*'
                         r'AnswerExtensionPopup\(popup_request_, drawn \? host_\.get\(\) : nullptr\);')
        for host, signature in ((self.win_host, r'void Host::DispatchExtensionViewOp\('),
                                (self.linux, r'void DispatchExtensionViewOp\(')):
            self.assertRegex(body(host, signature),
                             r'DesktopNativeViewReply\(handle\)\);\s*if \(handle != 0\) \{\s*'
                             r'hosted\.view->TakenByApp\(\);\s*\}\s*return;')

    def test_windows_install_prompts_name_profiles_the_way_the_host_does(self):
        profiles = strip_comments((WIN / 'profiles.cc').read_text())
        naming = re.search(r'DesktopNameOfProfile\(\s*profile,\s*base::BindRepeating\(&(\w+)\)',
                           body(profiles, r'std::string NameOfProfile\('))
        self.assertIsNotNone(naming, 'NameOfProfile must decode Windows profile directories')
        self.assertIn(f'base::BindRepeating(&{naming.group(1)})',
                      body(profiles, r'ProfileDisplayNameFn ProfileDisplayNames\(\)'))
        start = body(self.win_host, r'void Host::Start\(\)')
        opened = start.index('InstallDesktopExtensionInstallPrompt(') + len('InstallDesktopExtensionInstallPrompt')
        depth = 0
        for at in range(opened, len(start)):
            depth += {'(': 1, ')': -1}.get(start[at], 0)
            if depth == 0:
                break
        self.assertRegex(start[opened:at + 1], r',\s*ProfileDisplayNames\(\)\)$')

    def test_containers_are_advertised_once_and_reach_windows_tab_creation(self):
        self.assertIn('result.Set("tabContainers", true);', body(self.host_core, r'DesktopHostCore::BuildHostInfo\('))
        for host, info in (('linux', self.linux), ('windows', body(self.win_host, r'base::DictValue Host::Info\(\)'))):
            with self.subTest(host=host):
                self.assertNotIn('"tabContainers"', info)
        self.assertIn('BuildHostInfo(', body(self.win_host, r'base::DictValue Host::Info\(\)'))
        create = body(self.win_host, r'void Host::CreateTab\(')
        self.assertIn('Text(args, "container")', create)
        self.assertIn('ClaimPage(existing, container)', create)
        in_profile = body(self.win_host, r'void Host::CreateTabInProfile\(')
        self.assertIn('core_.OpenNewTab(\n      browser, key, url, container,', in_profile)

    def test_the_host_says_crashes_stay_in_their_profile_only_with_the_patch_that_keeps_them_there(self):
        info = body(self.win_host, r'base::DictValue Host::Info\(\)')
        self.assertEqual(info.count('return'), 1)
        self.assertRegex(info, r'result\.Set\("crashesStayInProfile", true\);\s*return result;')
        self.assertIn('chromium-win-data-dir-picks-profile.patch', (HERE / 'accepted-patches.txt').read_text().split())
        self.assertNotIn('crashesStayInProfile', self.host_core)

    def test_every_global_the_shared_layer_touches_is_built_on_windows(self):
        windows_patches = set((HERE / 'accepted-patches.txt').read_text().split())
        windows_layer = set((HERE / 'accepted-layer-sources.txt').read_text().split())
        patches = []
        for step in (line.split() for line in SERIES.read_text().splitlines() if line.startswith('chromium ')):
            if step[1] in windows_patches and (len(step) < 3 or 'win' in step[2].split(',')):
                added = '\n'.join(line[1:] for line in (REPO / 'engine/patches' / step[1]).read_text().splitlines()
                                  if line.startswith('+') and not line.startswith('+++'))
                patches.append((step[1], added))
        layer = [(str(path.relative_to(LAYER)), path.read_text()) for path in LAYER.rglob('*.cc')
                 if str(path.relative_to(LAYER)) in windows_layer]
        hosts = [(str(path.relative_to(WIN)), path.read_text()) for path in WIN.rglob('*.cc')]
        used = set()
        for path in DESKTOP.rglob('*.cc'):
            used |= set(re.findall(r'\b(g_ardia_\w+)\b', strip_comments(path.read_text())))
        self.assertTrue(used)
        for name in sorted(used):
            definition = re.compile(rf'^(?!extern\b)[A-Za-z_][^;\n]*\b{name}\b[^;\n]*(=|;|\()', re.M)
            with self.subTest(name=name):
                built = [where for where, text in patches + layer + hosts if definition.search(text)]
                self.assertTrue(built, f'{name} is used by the shared desktop layer but defined in nothing Windows builds')

    def test_the_lint_rule_names_exactly_the_shared_ops(self):
        rule = RULE.read_text()
        listed = re.search(r'NAME:\s*\n\s*regex: \^"\(([^)]*)\)"\$', rule)
        self.assertIsNotNone(listed, 'the rule must constrain NAME to the shared op list')
        self.assertEqual(sorted(listed.group(1).split('|')), sorted(set().union(*self.shared.values())))
        for banned in BANNED_IN_HOSTS:
            self.assertIn(banned, rule)

    @unittest.skipUnless(shutil.which('ast-grep'), 'ast-grep is not installed')
    def test_the_lint_rule_finds_nothing_in_either_host(self):
        scan = subprocess.run(
            ['ast-grep', 'scan', '-c', '.config/sgconfig.yml', '--filter', 'desktop-host-reimplements-shared-op',
             'engine/linux/src', 'engine/windows/src'],
            cwd=REPO, capture_output=True, text=True, timeout=120)
        self.assertEqual(scan.returncode, 0, scan.stdout + scan.stderr)


REGION_CALLS = ('SetWindowRgn|CombineRgn|ExtCreateRegion|CreateRectRgn|CreateRectRgnIndirect|'
                'CreateRoundRectRgn|CreateEllipticRgn|CreatePolygonRgn')


class PageRegionCallTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.sources = {str(path.relative_to(REPO)): strip_comments(path.read_text())
                       for pattern in ('*.cc', '*.h') for path in sorted((HERE / 'src').rglob(pattern))}
        cls.host = cls.sources['engine/windows/src/ardia/win/host.cc']

    def test_no_region_call_drops_its_result(self):
        dropped = re.compile(rf'(?:^|[;{{}}])\s*(?:::)?(?:{REGION_CALLS})\s*\(')
        for name, text in self.sources.items():
            with self.subTest(file=name):
                self.assertEqual(
                    [match.group(0).strip(' \n;{}') for match in dropped.finditer(text)], [],
                    'a refused region leaks a GDI handle and leaves the page half cut when its result is ignored')

    def test_tab_show_answers_with_whether_the_page_took_its_shape(self):
        show_tab = body(self.host, r'base::DictValue Host::ShowTab\(')
        self.assertRegex(show_tab, r'const bool shaped =\s*Shape\(')
        self.assertRegex(show_tab, r'if \(!shaped\) \{\s*return Error\([^;]*;\s*\}\s*return Ok\(\);\s*$')


if __name__ == '__main__':
    unittest.main()
