import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import tempfile
import unittest
from support import ROOT, REPO, SOURCE, LINUX, DESKTOP_SOURCE, method


PLUGIN_SOURCE = r'''
#include "ardia/linux/public/ardia_engine_api.h"

static const char* g_failure = "";
static int g_stopped = 0;

extern "C" {

uint32_t ARDIA_CALL ArdiaAppAbiVersion(void) {
  return ARDIA_APP_ABI_VERSION;
}

int32_t ARDIA_CALL ArdiaAppStart(const ArdiaEngineApi* engine) {
  if (!engine || engine->version < 2 || engine->size < sizeof(ArdiaEngineApi)) {
    g_failure = "v2 required";
    return 1;
  }
  g_failure = "";
  return ARDIA_APP_START_OK;
}

void ARDIA_CALL ArdiaAppStop(void) {
  g_stopped = 1;
}

const char* ARDIA_CALL ArdiaAppStartFailureText(void) {
  return g_failure;
}

}
'''


APP_POINTER_TYPES = r'(?:ArdiaEngine(?:Reply|EventSink|Task|FdReady|Ask)|ArdiaApp\w+Function)'
APP_ENTRY_POINTS = {'abi_version_fn', 'start_fn', 'stop_fn_', 'failure_text_fn_', 'event_sink_'}
NON_CODE = re.compile(
    r'(\b\d[\w.\']*)|//[^\n]*|/\*.*?\*/|R"(\w*)\(.*?\)\2"|"(?:\\.|[^"\\\n])*"|\'(?:\\.|[^\'\\\n])+\'', re.S)
APP_POINTER_NAMES = (
    r'(?:const\s+)?' + APP_POINTER_TYPES + r'[\s*&]+(\w+)\s*(?=[=;,)({])',
    r'\b(\w+)\s*=(?:\s*\()*\s*(?:reinterpret_cast|static_cast)\s*<\s*(?:const\s+)?' + APP_POINTER_TYPES,
    r'\b(\w+)\s*=(?:\s*\()*\s*\(\s*(?:const\s+)?' + APP_POINTER_TYPES + r'\s*\)',
)
WRAPPER_DECLARATION = re.compile(
    r'\s*(?:const\s+)?(?:' + APP_POINTER_TYPES + r'|std::unique_ptr<AppReply>|AppReply)\s+')
CONSTRUCTOR_COLON = re.compile(r'\)\s*(?:noexcept\s*)?(?<!:):(?!:)')
CONSTRUCTOR_BODY = re.compile(r'\s*\{')
INITIALIZER_NAME = re.compile(r'\s*\w+\s*')
COMMA = re.compile(r'\s*,')
PLAIN_ARGUMENT = re.compile(r'\(\s*(?:\w+|std::exchange\(\s*[\w.]+\s*,\s*nullptr\s*\))\s*\)')


def opening_of(code, close):
    depth = 0
    for index in range(close, -1, -1):
        depth += (code[index] == code[close]) - (code[index] == {')': '(', '}': '{'}[code[close]])
        if depth == 0:
            return index
    return -1


def initializer_end(code, index):
    name = INITIALIZER_NAME.match(code, index)
    if not name or code[name.end():name.end() + 1] not in ('(', '{'):
        return -1
    depth = 0
    for end in range(name.end(), len(code)):
        depth += (code[end] in '({') - (code[end] in ')}')
        if code[end] == ';':
            return -1
        if depth == 0:
            return end + 1
    return -1


def follows_constructor_head(statement):
    for head in CONSTRUCTOR_COLON.finditer(statement):
        index = head.end()
        while index >= 0 and statement[index:].strip():
            end = initializer_end(statement, index)
            comma = COMMA.match(statement, end) if end >= 0 else None
            index = comma.end() if comma else -1
        if index >= 0:
            return True
    return False


def precedes_constructor_body(code, index):
    while not CONSTRUCTOR_BODY.match(code, index):
        comma = COMMA.match(code, index)
        index = initializer_end(code, comma.end()) if comma else -1
        if index < 0:
            return False
    return True


def statement_before(code, position):
    index = position - 1
    while index >= 0 and code[index] not in ';{':
        opening = opening_of(code, index) if code[index] in ')}' else index
        braced = (re.search(r'\w\s*$', code[max(opening - 80, 0):max(opening, 0)]) and ';' not in code[opening:index]
                  and re.match(r'\s*,', code[index + 1:position]))
        if opening < 0 or (code[index] == '}' and not braced):
            break
        index = opening - 1
    return code[index + 1:position]


def direct_app_calls(source):
    code = NON_CODE.sub(lambda match: match.group(1) or re.sub(r'[^\n]', ' ', match.group(0)), source)
    names = APP_ENTRY_POINTS | {name for pattern in APP_POINTER_NAMES for name in re.findall(pattern, code)}
    call = re.compile(r'\b(?:' + '|'.join(sorted(names)) + r')(?:\s*\))*\s*(?=\()')
    lines = set()
    for match in call.finditer(code):
        bare = ')' not in match.group()
        condition = -1 if bare else opening_of(code, match.start() + match.group().rindex(')'))
        if condition >= 0 and re.search(r'\b(?:if|while|for|switch|catch)\s*$', code[max(condition - 20, 0):condition]):
            continue
        statement = statement_before(code, match.start())
        declaration = re.match(r'(\((?:[^;]*)\))\s*;', code[match.end():])
        argument = PLAIN_ARGUMENT.match(code, match.end())
        wrapped = bool(bare and WRAPPER_DECLARATION.fullmatch(statement) and declaration
                       and not call.search(declaration.group(1)))
        initialized = bool(bare and argument and follows_constructor_head(statement)
                           and precedes_constructor_body(code, argument.end()))
        if not (wrapped or initialized):
            lines.add(code.count('\n', 0, match.start()) + 1)
    return sorted(lines)


class LinuxAppHostTests(unittest.TestCase):
    def test_devtools_uses_shared_tab_observation_and_close(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        self.assertIn('using AppTabObserver = ardia::desktop::DesktopTabObserver;', host)
        self.assertIn('AppTabObserver::Attach(tab,', host)
        self.assertIn('delegate.send = base::BindRepeating(&LinuxAppHost::Emit,', host)
        self.assertIn('ardia::desktop::DispatchDesktopTabOp(', host)
        self.assertNotIn('"closeDevTools"', host)

    def test_hosted_tabs_attach_page_channel_and_configure_link_peek_keys(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        self.assertIn('#include "ardia/linux/ac_linux_page_channel.h"', host)
        self.assertEqual(host.count('AppTabObserver::Attach('), 1)
        self.assertIn('AppTabObserver* observer = AttachTab(offered, key);', host)
        self.assertIn('base::BindOnce(&LinuxAppHost::AttachTab, base::Unretained(this))', host)
        self.assertIn('hooks.attach_tab = base::BindRepeating(&LinuxAppHost::AttachTab,', host)
        dispatch = method(host, '  void DispatchHostCall(')
        self.assertIn('if (verb == "peek.config") {\n      reply.SendDict(ConfigurePageLinks(args));\n      return;\n    }', dispatch)
        linux_host = (LINUX / 'ac_linux_host.cc').read_text()
        self.assertLess(
            linux_host.index('g_ardia_linux_page_host_binder = &ardiacore::RegisterLinuxPageHostBinder;'),
            linux_host.index('if (ardiacore::StartLinuxAppHost()) return;'),
        )

    def test_gpui_peek_channel_lifecycle_across_attach_replace_and_detach(self):
        compiler = os.environ.get('CXX', 'c++')
        channel_src = (LINUX / 'ac_linux_page_channel.cc').read_text()
        host_src = (LINUX / 'ac_linux_app_host.cc').read_text()
        channel_methods = '\n'.join(
            method(channel_src, signature)
            for signature in (
                'void PushOptionsToChannels()',
                'const char* Disposition(LinuxLinkOutcome outcome)',
                'void LinuxPageChannel::Attach(LinuxPageChannelHooks hooks)',
                'void LinuxPageChannel::Detach()',
                'void LinuxPageChannel::LetGo()',
                'bool LinuxPageChannel::PeeksOtherSites() const',
                'LinuxLinkTabMatch LinuxPageChannel::MatchLinkTab(',
                'uint64_t LinuxPageChannel::PlainClick() const',
                'bool LinuxPageChannel::TakePlainClick(uint64_t click)',
                'void LinuxPageChannel::Greet(content::RenderFrameHost& frame)',
                'void LinuxPageChannel::PushOptions()',
                'void LinuxPageChannel::Post(const std::string& kind, const std::string& json)',
                'void LinuxPageChannel::Accept(content::RenderFrameHost& frame, LinuxPageMessage message)',
                'void LinuxPageChannel::Follow(content::RenderFrameHost& frame, const std::string& url, const std::string& reason)',
                'void LinuxPageChannel::Peek(content::RenderFrameHost& frame, const base::DictValue& data)',
                'void LinuxPageChannel::LinkDrop(const std::string& spec)',
                'void LinuxPageChannel::WebContentsDestroyed()',
                'base::DictValue ConfigureLinuxPageLinks(const base::DictValue& args)',
            )
        )
        host_methods = '\n'.join(
            method(host_src, signature)
            for signature in (
                '  void StopWatchingBrowsers() {',
                '  bool ShowsTab(content::WebContents* contents) const {',
                '  void AttachPageChannel(content::WebContents* contents) {',
                '  void DetachPageChannel(content::WebContents* contents) {',
                '  base::DictValue ConfigurePageLinks(const base::DictValue& args) {',
                '  LinuxPageChannel* ChannelOf(const std::string& key) const {',
                '  void OfferTab(ardia::desktop::DesktopOpenedTab opened,',
                '  void OfferClickedTab(base::DictValue payload,',
                '  AppTabObserver* AttachTab(content::WebContents* tab, std::string key) {',
                '  void ReplaceTabContents(Browser* browser,',
                '  void OnTabStripModelChanged(TabStripModel* tab_strip_model,',
            )
        )
        with tempfile.TemporaryDirectory(prefix='ardia-gpui-peek-lifecycle-') as directory:
            root = Path(directory)
            base_dir = root / 'base'
            base_dir.mkdir(parents=True, exist_ok=True)
            (base_dir / 'values.h').write_text(f'#include "{ROOT / "tests/fixtures/page_state.h"}"\n#include <limits>\n')
            harness = root / 'peek_lifecycle.cc'
            harness.write_text(
                PEEK_LIFECYCLE_PRELUDE
                .replace('__CHANNEL_METHODS__', channel_methods)
                .replace('__HOST_METHODS__', host_methods)
                + PEEK_LIFECYCLE_TESTS
            )
            binary = root / 'peek-lifecycle'
            subprocess.run(
                [compiler, '-std=c++20', '-Wall', '-Wextra', '-Werror', '-g',
                 '-fsanitize=address,undefined', '-fno-omit-frame-pointer',
                 '-I', str(root), '-I', str(SOURCE), '-I', str(DESKTOP_SOURCE),
                 str(harness),
                 str(LINUX / 'ac_linux_page_messages.cc'),
                 str(LINUX / 'ac_linux_link_gesture.cc'),
                 str(LINUX / 'ac_linux_link_tabs.cc'),
                 '-o', str(binary)],
                check=True, text=True, timeout=120,
            )
            result = subprocess.run(
                [str(binary)],
                text=True, timeout=30, capture_output=True,
                env={**os.environ, 'UBSAN_OPTIONS': 'halt_on_error=1'},
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            clicks = json.loads((REPO / 'crates/app/tests/fixtures/peek-clicks.json').read_text())
            self.assertEqual([json.loads(line) for line in result.stdout.splitlines()], clicks)

    def test_a_tab_a_page_opens_is_offered_with_the_click_behind_it(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        offer = method(host, '  void NoteOpenedTab(')
        self.assertLess(offer.index('extension_windows_.DescribeOffer('), offer.index('OfferTab(std::move(opened), contents);'))
        self.assertEqual(host.count('Emit("tab.opened"'), 2)

    def test_a_key_pressed_after_a_click_reaches_the_click_gate(self):
        channel = (LINUX / 'ac_linux_page_channel.cc').read_text()
        seen = method(channel, 'void LinuxPageChannel::OnInputEvent(')
        key = 'Type::kKeyDown))\n    Gate().NoteKey(static_cast<const blink::WebKeyboardEvent&>(event).windows_key_code);'
        self.assertIn(key, seen)
        self.assertLess(seen.index(key), seen.index('return;'))

    def test_copied_engine_api_header_matches_canonical_crate_header(self):
        canonical = (REPO / 'crates/engine/include/ardia_engine_api.h').read_bytes()
        copied = (LINUX / 'public/ardia_engine_api.h').read_bytes()
        self.assertEqual(copied, canonical)

    def test_core_state_machines_abi_layout_and_dlopen_lifecycle(self):
        compiler = os.environ.get('CXX', 'c++')
        shared_flag = '-dynamiclib' if platform.system() == 'Darwin' else '-shared'
        plugin_name = 'libardia_app_test.dylib' if platform.system() == 'Darwin' else 'libardia_app_test.so'
        link_dl = [] if platform.system() == 'Darwin' else ['-ldl', '-lpthread']
        with tempfile.TemporaryDirectory(prefix='ardia-linux-app-host-') as directory:
            root = Path(directory)
            plugin_cc = root / 'plugin.cc'
            plugin_cc.write_text(PLUGIN_SOURCE)
            plugin_lib = root / plugin_name
            subprocess.run(
                [compiler, '-std=c++20', '-Wall', '-Wextra', '-Werror', '-fPIC', shared_flag,
                 '-I', str(SOURCE), str(plugin_cc), '-o', str(plugin_lib)],
                check=True, text=True, timeout=120,
            )
            binary = root / 'app-host-core'
            subprocess.run(
                [compiler, '-std=c++20', '-Wall', '-Wextra', '-Werror', '-g',
                 '-fsanitize=address,undefined', '-fno-omit-frame-pointer',
                 '-I', str(SOURCE), '-I', str(DESKTOP_SOURCE),
                 str(ROOT / 'tests/app_host_core_test.cc'),
                 str(LINUX / 'ac_linux_app_core.cc'),
                 *link_dl, '-o', str(binary)],
                check=True, text=True, timeout=180,
            )
            result = subprocess.run(
                [str(binary), str(plugin_lib)],
                text=True, timeout=60, capture_output=True,
                env={**os.environ, 'UBSAN_OPTIONS': 'halt_on_error=1'},
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertEqual(result.stdout, 'ok\n')

    def test_glib_fd_watcher_readiness_unwatch_and_stop_all(self):
        pkg_config = shutil.which('pkg-config')
        if not pkg_config:
            if platform.system() == 'Linux':
                self.fail('pkg-config is required on Linux')
            self.skipTest('pkg-config is unavailable')
        glib = subprocess.run(
            [pkg_config, '--cflags', '--libs', 'glib-2.0'],
            capture_output=True, text=True, timeout=30,
        )
        if glib.returncode != 0:
            if platform.system() == 'Linux':
                self.fail(f'glib-2.0 is required on Linux: {glib.stderr}')
            self.skipTest('glib-2.0 is unavailable')
        compiler = os.environ.get('CXX', 'c++')
        with tempfile.TemporaryDirectory(prefix='ardia-linux-fd-watch-') as directory:
            binary = Path(directory) / 'fd-watch-test'
            subprocess.run(
                [compiler, '-std=c++20', '-Wall', '-Wextra', '-Werror', '-g',
                 '-DUSE_GLIB', '-fsanitize=address,undefined', '-fno-omit-frame-pointer',
                 '-I', str(SOURCE), '-I', str(DESKTOP_SOURCE),
                 str(ROOT / 'tests/fd_watch_test.cc'),
                 str(LINUX / 'ac_linux_fd_watch.cc'),
                 str(LINUX / 'ac_linux_app_core.cc'),
                 *glib.stdout.split(), '-o', str(binary)],
                check=True, text=True, timeout=180,
            )
            result = subprocess.run(
                [str(binary)],
                text=True, timeout=60, capture_output=True,
                env={**os.environ, 'UBSAN_OPTIONS': 'halt_on_error=1'},
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertEqual(result.stdout, 'ok\n')

    def test_a_tab_an_extension_opens_stays_in_the_window_it_was_opened_in(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        adopt = host[host.index('content::WebContents* offered = FindOffered(adopt);'):]
        adopt = adopt[:adopt.index('core_.EraseOffer(*adopt_id);')]
        stays = adopt.index('!StaysWhereOpened(offered, parent) &&')
        self.assertLess(stays, adopt.index('!PlaceTabInParent(offered, parent, key)'))
        rule = host[host.index('bool StaysWhereOpened(content::WebContents* contents, uint64_t parent) {'):]
        rule = rule[:rule.index('\n  }\n')]
        for condition in (
            'found == hosted_.end()',
            'found->second.parent != parent',
            'found->second.profile !=',
            '!model->GetOpenerOfTabAt(index)',
            '!contents->GetFirstWebContentsInLiveOriginalOpenerChain()',
        ):
            self.assertIn(condition, rule)

    def test_moving_a_tab_to_another_window_leaves_the_tabs_that_share_its_browser(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        place = host[host.index('bool PlaceTabInParent(content::WebContents* contents,'):]
        place = place[:place.index('\n  }\n')]
        whole = place.index('if (owns_browser && from->GetTabStripModel()->count() == 1) {')
        moved = place.index('if (!MoveTab(contents, from, target)) {')
        self.assertLess(whole, moved)
        self.assertIn('left->second.owner_key.clear();', place[moved:])

    def test_moving_a_shown_tab_with_its_browser_hides_it_whoever_placed_it(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        place = method(host, 'bool PlaceTabInParent(')
        whole = method(place, 'if (owns_browser && from->GetTabStripModel()->count() == 1)')
        whole = ' '.join(whole.split())
        hides = ('if (!current->second.shown.empty()) { '
                 'HidePage(from, current->second, !current->second.app_owned_placement); }')
        self.assertIn(hides, whole)
        self.assertLess(whole.index(hides), whole.index('current->second.parent = parent;'))

    def test_showing_a_tab_that_shares_a_browser_leaves_the_tab_shown_before_it_hidden(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        show = host[host.index('base::DictValue ShowTab(const base::DictValue& args, uint64_t parent) {'):]
        show = show[:show.index('base::DictValue CloseTab(')]
        left = show.index('if (!hosted.shown.empty() && hosted.shown != key) {')
        self.assertIn('previous && previous != contents && BrowserOf(previous) == browser', show[left:left + 300])
        self.assertIn('NoteShownTabLeft(browser, previous);', show[left:left + 300])
        self.assertLess(show.index('model->ActivateTabAt(index);'), left)
        self.assertLess(left, show.index('hosted.shown = key;'))
        self.assertLess(show.index('hosted.shown = key;'), show.index('NoteTabShownByHost(contents, true);'))

    def test_a_bound_tab_already_in_the_window_it_is_placed_in_does_not_move(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        place = host[host.index('bool PlaceTabInParent(content::WebContents* contents,'):]
        place = place[:place.index('\n  }\n')]
        stays = place.index('current->second.parent == parent &&\n'
                            '        (current->second.owner_key == key || (bound && bound->key() == key))) {\n'
                            '      return true;')
        self.assertLess(stays, place.index('Browser* target = NewPage(parent, profile);'))
        self.assertIn('current->second.profile == profile &&', place[stays - 120:stays])

    def test_every_call_into_the_app_library_skips_cfi(self):
        helper = (LINUX / 'ac_linux_app_call.h').read_text()
        self.assertIn('clang::no_sanitize("cfi-icall")', helper)
        self.assertIn('gnu::noinline', helper)
        self.assertIn('CallIntoApp(Function function', helper)
        for name in ('ac_linux_app_host.cc', 'ac_linux_app_core.cc', 'ac_linux_fd_watch.cc'):
            calls = direct_app_calls((LINUX / name).read_text())
            self.assertEqual(calls, [], f'{name} calls app pointers directly at lines {calls}; '
                             'call them through CallIntoApp so cfi-icall does not trap on a pointer from dlsym')

    def test_the_cfi_guard_flags_every_direct_call_it_does_not_explicitly_allow(self):
        source = """
void Api(ArdiaEngineReply reply, ArdiaEngineFdReady ready, const ArdiaEngineTask& done, ArdiaEngineTask incoming);
event_sink_(context, "t", "{}");
source->ready(nullptr, 1, 2);
this->event_sink_(nullptr, "t", "{}");
quiet ? Skip() : event_sink_(nullptr, "t", "{}");
Note(context, event_sink_(context, "t", "{}"));
switch (code) { case (Code()): stop_fn_(); }
static_assert(ok && abi_version_fn());
bool flag = (ok && abi_version_fn());
    : version(ok && abi_version_fn()) {}
auto Run(bool ok) -> struct Result { if (ok && abi_version_fn()) return {}; }
void Fire() const & { done(nullptr); }
Holder(ArdiaEngineReply callback) : callback_(callback(nullptr, "{}")) {}
for (ArdiaEngineTask step = Next(); step; step(nullptr)) {}
for (int i = 0; abi_version_fn() > i; ++i) {}
ArdiaEngineTask task(incoming); task(nullptr);
ArdiaEngineTask listed{incoming}; listed(nullptr);
low<true> abi_version_fn();
AppReply wrapped(stop_fn_());
ArdiaEngineTask nested(abi_version_fn());
    : ready(ready(nullptr, 1, 2)),
stop_fn_
();
void F(ArdiaEngineTask task) {
  task(context),
  Finish(); }
void G(ArdiaEngineTask task) {
  task(context)
; }
auto stop = reinterpret_cast<ArdiaAppStopFunction>(dlsym(h, "x")); stop();
Check(1'000, (task(0), 2'000));
Entry(int fd) : fd_(fd) { switch (fd) { case (Code()): task(context), Finish(); } }
(task)(nullptr);
((task))(nullptr);
(*task)(nullptr);
auto stop = (reinterpret_cast<ArdiaAppStopFunction>(p)); stop();
std::move(task)(nullptr);
void H(ArdiaEngineTask task) { if (ok) { Run(); } else { Skip(); } task(context), Finish(); }
if (task) (task)(nullptr);
while (ok) ((task))(nullptr);
Entry(ArdiaEngineTask task) : task_(task), fd_{Fd{RawFd{task(0)}}} {}
Entry(ArdiaEngineTask task) : fd_(Fd(Raw(Wrap(task(0))))), task_(task) {}
"""
        self.assertEqual(direct_app_calls(source), list(range(3, 24)) + [26, 29, 31, 32] + list(range(33, 44)))

    def test_the_cfi_guard_allows_call_into_app_wrapper_declarations_and_plain_member_initializers(self):
        source = """
void Api(ArdiaEngineReply reply, ArdiaEngineFdReady ready, ArdiaEngineTask incoming);
CallIntoApp(event_sink_, context, "t", "{}");
CallIntoApp(source->ready, nullptr, 1, 2);
const uint32_t app_abi = abi_version_fn ? CallIntoApp(abi_version_fn) : 1u;
AppReply reply(reply_cb, context, inline_flag);
std::unique_ptr<AppReply> reply(static_cast<AppReply*>(context));
ArdiaEngineTask task(incoming);
const ArdiaEngineFdReady watcher(ready);
ArdiaEngineTask task_ = nullptr;
Entry(ArdiaEngineTask task) : fd_{0}, task_(task) {}
Entry(ArdiaEngineTask task) : fd_{Fd{0}}, task_(task) {}
Entry(ArdiaEngineTask task) : fd_{Fd{RawFd{0}}}, task_(task) {}
Entry(ArdiaEngineTask task) : fd_(Fd{RawFd{0}}), task_(task) {}
Entry(ArdiaEngineTask task) : fd_{Fd(0)}, task_(task) {}
Entry(ArdiaEngineTask task) : fd_(Fd{Raw(Wrap{0})}), size_{Size(Fd{1})},
      task_(task) {}
Entry(ArdiaEngineTask task) : task_(task), fd_{Fd{RawFd{0}}} {}
Entry(ArdiaEngineTask task) : size_(Size(Wrap(Raw(1)))), task_(task), fd_(Fd(Raw(Wrap(0)))) {}
void Guarded(ArdiaEngineTask task) { if (task) (void)CallIntoApp(task, nullptr); }
Entry(ArdiaEngineTask task, int) : fd_{0},
      task_(task),
      size_{1}, flag_(true) {}
Entry(ArdiaEngineFdReady ready, Entry&& other) noexcept
    : fd_(0),
      ready(ready),
      stop_fn_(nullptr),
      callback_(std::exchange(other.callback_, nullptr)),
      context_{nullptr} {}
Log("stop_fn_(now)", 'x', 1'000);
"""
        self.assertEqual(direct_app_calls(source), [])

    def test_the_tab_scoped_popup_blocker_is_only_reached_through_a_live_lookup(self):
        desktop = (REPO / 'engine/desktop/src/ardia/desktop/ac_desktop_tab_observer.cc').read_text()
        self.assertIn('popups_ != blocked_content::PopupBlockerTabHelper::FromWebContents(', desktop)
        self.assertIn('if (auto* popups = LivePopups()) {', desktop)
        self.assertNotIn('popups_->', desktop)

    def test_the_app_library_stops_once_and_keeps_no_browser_it_stopped_watching(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()

        def body(signature):
            start = host.index(signature)
            return host[start:host.index('\n  }\n', start)]

        self.assertIn('if (std::exchange(library_stopped_, true)) {', body('  void StopLibrary() {'))
        self.assertEqual(host.count('browser_observation_.Reset();'), 1)
        def in_order(text, calls, where):
            places = [text.find(call) for call in calls]
            self.assertNotIn(-1, places, f'{where} is missing one of {calls}')
            self.assertEqual(places, sorted(places), f'{where} must run {calls} in this order')

        for stop in ('  void StopLibrary() {', '  void FailStart('):
            in_order(body(stop), ('DetachAllWindows();', 'StopWatchingBrowsers();', 'weak_factory_.InvalidateWeakPtrs();'), stop)
        watching = body('  void StopWatchingBrowsers() {')
        for cleared in ('hosted_.clear();', 'core_.ClearBrowsers();', 'browser_observation_.Reset();'):
            in_order(watching, ('TabStripModelObserver::StopObservingAll(this);', cleared), 'StopWatchingBrowsers()')
        host_core = (REPO / 'engine/desktop/src/ardia/desktop/ac_desktop_host_core.cc').read_text()
        self.assertIn('void DesktopHostCore::ClearBrowsers() {\n  foreign_.clear();\n  popup_browsers_.clear();\n}', host_core)
        create = body('  void FinishCreateTab(')
        guard = create.index('if (library_stopped_ || quit_committed_) {')
        guard_open = create.index('{', guard)
        guard_close = create.index('}', guard_open)
        self.assertNotIn('{', create[guard_open + 1:guard_close])
        send_error = create.index('reply.SendError(', guard_open)
        early_return = create.index('return;', send_error)
        first_work = min(create.index(later) for later in ('if (!profile) {', 'FindTab(key)', 'NewPage('))
        self.assertLess(guard_open, send_error)
        self.assertLess(send_error, early_return)
        self.assertLess(early_return, guard_close)
        self.assertLess(guard_close, first_work)

    def test_container_profile_ops_reach_the_container_engine_services(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        dispatch = host[host.index('void DispatchProfileOp('):host.index('void DispatchWindowOp(')]
        self.assertIn('DispatchDesktopProfileOp(', dispatch)
        profile_ops = (REPO / 'engine/desktop/src/ardia/desktop/ac_desktop_profile_ops.cc').read_text()
        shared = profile_ops[profile_ops.index('void DispatchDesktopProfileOp('):]
        flat = re.sub(r'\s+', ' ', shared)
        self.assertIn('op == "clearBrowsingData" || op == "container_clear" || op == "container_delete"', flat)
        self.assertIn(
            'op == "clearBrowsingData" ? "ac_browsing_data_clear" '
            ': op == "container_clear" ? "ac_container_clear" : "ac_container_delete"',
            flat,
        )
        self.assertIn('RunEngineServiceCall', profile_ops)

    def test_a_shown_page_is_shown_to_chromium_without_taking_focus_whoever_placed_it(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        show = host[host.index('base::DictValue ShowTab('):host.index('base::DictValue CloseTab(')]
        self.assertIn('window && !window->IsVisible()) {\n      window->ShowInactive();', show)
        self.assertNotIn('->Show()', show)
        placement = show.index('if (has_frame && (!hosted.app_owned_placement || IsRunningOnWayland())) {')
        placement_end = show.index('hosted.parent = parent;', placement)
        self.assertLess(placement_end, show.index('ShowInactive()'))
        self.assertLess(show.index('ShowInactive()'), show.index('NoteTabShownByHost(contents, true);'))
        self.assertLess(show.index('NoteTabShownByHost(contents, true);'), show.index('contents->UpdateWebContentsVisibility(content::Visibility::VISIBLE);'))

    def test_a_hosted_page_chromium_shows_or_activates_asks_the_app_instead_of_mapping_itself(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        start = method(host, '  bool StartLibrary(')
        self.assertLess(start.index('InstallDesktopHostHooks(*this);'), start.index('dlopen('))
        self.assertIn('NoteLinuxDragEnded([browser]', start)
        self.assertIn('DesktopHostCore::BrowserOf(contents) == browser', start)
        for stop in ('  void StopLibrary() {', '  void FailStart('):
            self.assertIn('UninstallDesktopHostHooks();', method(host, stop), stop)
            self.assertIn('g_ardia_linux_drag_ended = nullptr;', method(host, stop), stop)

        patch = (REPO / 'engine/patches/chromium-linux-companion-browsers.patch').read_text()
        asks = []
        function = None
        for line in patch.splitlines():
            named = re.search(r'(?:^@@ .* @@ |^[ +])[\w:<>* ]*\bBrowserView::(\w+)\(', line)
            if named:
                function = named.group(1)
            if line.startswith('--- '):
                function = None
            asked = re.search(r'g_ardia_linux_present_companion\(browser_\.get\(\), (true|false)\)', line)
            if asked and function:
                asks.append((function, asked.group(1)))
        activating = {name for name, activate in asks if activate == 'true'}
        self.assertEqual(activating, {'Show', 'Activate'})
        self.assertIn('ShowInactive', {name for name, activate in asks if activate == 'false'})


    def test_the_shell_reads_paste_text_from_chromiums_copy_paste_clipboard(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        ops = host[host.index('void DispatchEngineOp('):host.index('void CloseBrowsersOfProfile(')]
        self.assertIn('if (op == "readClipboardText") {\n      ardia::desktop::ReadDesktopClipboardText(', ops)
        self.assertNotIn('ui::Clipboard', host)
        shared = (DESKTOP_SOURCE / 'ardia/desktop/ac_desktop_clipboard.cc').read_text()
        read = shared[shared.index('void ReadOutsideTheCaller('):shared.index('void WriteOutsideTheCaller(')]
        posted = shared[shared.index('void ReadDesktopClipboardText('):shared.index('void WriteDesktopClipboardText(')]
        self.assertIn('GetCurrentDefault()->PostTask(', posted)
        self.assertIn('base::BindOnce(&ReadOutsideTheCaller, std::move(reply))', posted)
        self.assertNotIn('ReadText(', posted)
        self.assertIn('clipboard->ReadText(\n      ui::ClipboardBuffer::kCopyPaste,', read)
        self.assertIn('result.Set("text", base::UTF16ToUTF8(text));', read)

    def test_the_shell_writes_the_apps_copies_to_chromiums_copy_paste_clipboard(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        ops = host[host.index('void DispatchEngineOp('):host.index('void CloseBrowsersOfProfile(')]
        self.assertIn('if (op == "writeClipboardText") {\n      ardia::desktop::WriteDesktopClipboardText(', ops)
        self.assertNotIn('ScopedClipboardWriter', host)
        shared = (DESKTOP_SOURCE / 'ardia/desktop/ac_desktop_clipboard.cc').read_text()
        posted = shared[shared.index('void PostWrite('):].split('\n}', 1)[0]
        write = shared[shared.index('void WriteOutsideTheCaller('):shared.index('void PostWrite(')]
        plain = shared[shared.index('void WriteDesktopClipboardText('):shared.index('void WriteConcealedDesktopClipboardText(')]
        self.assertIn('PostWrite(args, false, std::move(reply));', plain)
        self.assertIn('args.FindString("text")', posted)
        self.assertIn('GetCurrentDefault()->PostTask(', posted)
        self.assertNotIn('ScopedClipboardWriter', posted)
        self.assertIn('ui::ScopedClipboardWriter writer(ui::ClipboardBuffer::kCopyPaste);\n    writer.WriteText(std::move(text));', write)
        self.assertLess(write.index('writer.WriteText('), write.index('std::move(reply).Run(base::Value(OkDict()));'))

    def test_the_shell_marks_a_concealed_copy_confidential_under_its_own_op(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        ops = host[host.index('void DispatchEngineOp('):host.index('void CloseBrowsersOfProfile(')]
        self.assertIn('if (op == "writeConcealedClipboardText") {\n      ardia::desktop::WriteConcealedDesktopClipboardText(', ops)
        shared = (DESKTOP_SOURCE / 'ardia/desktop/ac_desktop_clipboard.cc').read_text()
        concealed = shared[shared.index('void WriteConcealedDesktopClipboardText('):]
        self.assertIn('PostWrite(args, true, std::move(reply));', concealed)
        posted = shared[shared.index('void PostWrite('):].split('\n}', 1)[0]
        self.assertRegex(posted, r'BindOnce\(&WriteOutsideTheCaller, base::UTF8ToUTF16\(\*text\),\s*confidential, std::move\(reply\)\)')
        write = shared[shared.index('void WriteOutsideTheCaller('):shared.index('void PostWrite(')]
        opened = write.index('ui::ScopedClipboardWriter writer(')
        scope = write[opened:write.index('\n  }\n', opened)]
        self.assertIn('writer.WriteText(std::move(text));\n    if (confidential) {\n      writer.MarkAsConfidential();\n    }', scope)
        self.assertNotIn('LOG(', shared)

    def test_wayland_copies_one_png_and_its_text_in_one_posted_write(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        shared = (DESKTOP_SOURCE / 'ardia/desktop/ac_desktop_clipboard.cc').read_text()
        bridge = (REPO / 'crates/app-host/src/clipboard_image.rs').read_text()
        self.assertIn('"op": "writeClipboardImage"', bridge)
        self.assertIn('if (op == "writeClipboardImage") {\n      ardia::desktop::WriteDesktopClipboardImage(', host)
        op = shared[shared.index('void WriteDesktopClipboardImage('):]
        self.assertIn('args.FindString("mime")', op)
        self.assertIn('*mime != "image/png"', op)
        self.assertIn('args.FindString("data")', op)
        self.assertIn('args.FindString("text")', op)
        self.assertLess(op.index('data->size() >'), op.index('base::Base64Decode('))
        self.assertIn('GetCurrentDefault()->PostTask(', op)
        self.assertIn('base::BindOnce(&WriteImageOutsideTheCaller', op)
        write = shared[shared.index('void WriteImageOutsideTheCaller('):shared.index('void ReadDesktopClipboardText(')]
        self.assertLess(write.index('width * height > kMaxPixels'), write.index('gfx::PNGCodec::Decode('))
        self.assertLess(write.index('bitmap.drawsNothing()'), write.index('ui::ScopedClipboardWriter'))
        self.assertEqual(write.count('ui::ScopedClipboardWriter'), 1)
        self.assertIn('ui::ClipboardBuffer::kCopyPaste', write)
        self.assertIn('writer.WriteText(', write)
        self.assertLess(write.index('writer.WriteImage('), write.index('std::move(reply).Run(base::Value(OkDict()))'))

    def test_a_hidden_page_stops_rendering_but_its_window_stays_mapped_for_gpui(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        left = host[host.index('void NoteShownTabLeft('):host.index('void HidePage(')]
        self.assertIn('NoteTabShownByHost(shown, false);\n    shown->UpdateWebContentsVisibility(content::Visibility::HIDDEN);', left)
        hide = host[host.index('void HidePage('):host.index('void CreateTab(')]
        self.assertLess(hide.index('if (content::WebContents* shown = FindTab(hosted.shown)) {'),
                        hide.index('NoteShownTabLeft(browser, shown);'))
        self.assertNotIn('->Hide()', hide)
        self.assertNotIn('->Hide()', left)
        self.assertIn('ReleaseBrowserCapture(browser);', hide)
        release = host[host.index('static void ReleaseBrowserCapture('):host.index('void HidePage(')]
        self.assertIn('aura::client::GetCaptureClient(root)', release)
        self.assertIn('capture && root->Contains(capture)', release)
        self.assertIn('capture_client->ReleaseCapture(capture);', release)
        observer_src = (REPO / 'engine/desktop/src/ardia/desktop/ac_desktop_tab_observer.cc').read_text()
        rehide = observer_src[observer_src.index('void DesktopTabObserver::OnVisibilityChanged('):observer_src.index('void DesktopTabObserver::OnRecentlyAudibleChanged(')]
        self.assertIn('ShownByHost(web_contents()) != false) {\n    return;', rehide)
        self.assertIn('PostTask(', rehide)
        self.assertIn('ShownByHost(contents.get()) == false', rehide)
        self.assertIn('contents->UpdateWebContentsVisibility(\n                  content::Visibility::HIDDEN);', rehide)
        replace = host[host.index('void ReplaceTabContents('):host.index('void OnTabStripModelChanged(')]
        self.assertIn('const bool was_hidden =\n        !shown_in_browser && old_contents && ShownByHost(old_contents) == false;', replace)
        self.assertIn('} else if (hidden) {\n                NoteTabShownByHost(contents, false);\n              }', replace)

    def test_hosted_link_previews_move_to_the_top_of_the_page(self):
        patch = (REPO / 'engine/patches/chromium-hosted-link-preview.patch').read_text()
        self.assertIn('chromium chromium-hosted-link-preview.patch linux',
                      (REPO / 'engine/patches/series').read_text().splitlines())

        def added_code(marker):
            hunk, = (part for part in patch.split('\n@@ ')[1:] if marker in part)
            return ''.join(line[1:] for line in hunk.splitlines(keepends=True)
                           if line.startswith('+') and not line.startswith('+++'))

        configure = next(line for line in patch.splitlines() if 'bubble->SetStayInPage' in line)
        probe = r"""
#include <cassert>

namespace gfx {
struct Rect { int x, y, width, height; };
}
struct Point { int left, top; int x() const { return left; } int y() const { return top; } };
struct Size { int w = 236; int width() const { return w; } int height() const { return 45; } };
struct Page { int h = 661; Page bounds() const { return *this; } int height() const { return h; } };
struct Bubble {
  Page page;
  Point top_left{272, 130}, position_{-1, 617};
  Size size_;
  gfx::Rect bounds{};
  bool rtl = false, contains_mouse_ = false;
  int moves = 0, ordinary_moves = 0;
""" + added_code('bool stay_in_page_') + added_code('void SetStayInPage') + r"""
  void SetBounds(gfx::Rect rect) { bounds = rect; ++moves; }
  void RepositionPopup() {
    const int kWindowMargin = 8, kBubblePaintMargin = 9;
    auto* popup_ = this;
""" + added_code('popup_->SetBounds') + r"""
  }
  void HideInstantly() {
    auto* status_bubble_ = this;
""" + added_code('status_bubble_->show_at_top_') + r"""
  }
  void Exit() {
    contains_mouse_ = false;
""" + added_code('if (left_content)') + r"""
  }
  void ReplaceExpandedLink(Point last_mouse_moved_location_) {
""" + added_code('if (is_expanded_ && !url.is_empty())') + r"""
  }
  void CheckMove(int x, int y, int expected_y) {
    contains_mouse_ = true;
    AvoidMouse({x, y});
    assert(bounds.y == expected_y);
  }
  void AvoidMouse(Point location) {
    const int kMousePadding = 20;
    auto* base_view_ = &page;
    const int x = location.x() - top_left.x();
    Point relative_location{rtl ? 881 - x : x - position_.x(),
                            location.y() - top_left.y() - position_.y()};
""" + added_code('const bool at_top') + r"""
    ++ordinary_moves;
  }
};
void check(bool normal, bool supports_strip, bool hosted, bool rtl = false) {
  const auto GetIsNormalType = [=] { return normal; };
  const auto GetSupportsTabStrip = [=] { return supports_strip; };
  Bubble preview;
  auto* bubble = &preview;
""" + configure[1:] + r"""
  if (!hosted) {
    preview.CheckMove(356, 769, 0);
    assert(preview.ordinary_moves == 1 && !preview.moves);
    preview.Exit();
    assert(preview.bounds.y == 747);
    return;
  }
  preview.rtl = rtl;
  preview.position_.left = rtl ? 646 : -1;
  const int x = rtl ? 1069 : 356;
  preview.RepositionPopup();
  constexpr int top = 129, bottom = 747;
  preview.CheckMove(x, 727, bottom);
  preview.CheckMove(x, 728, top);
  assert(preview.bounds.x == (rtl ? 918 : 271));
  const int moves = preview.moves;
  preview.CheckMove(x, 724, top);
  assert(preview.moves == moves);
  preview.CheckMove(x, 723, bottom);
  preview.CheckMove(rtl ? 897 : 527, 769, bottom);
  preview.CheckMove(rtl ? 898 : 526, 769, top);
  preview.CheckMove(rtl ? 894 : 530, 769, top);
  preview.CheckMove(rtl ? 893 : 531, 769, bottom);
  preview.ReplaceExpandedLink({x, 769});
  assert(preview.bounds.y == top);
  const int moves_before_exit = preview.moves;
  preview.Exit();
  preview.ReplaceExpandedLink({x, 400});
  assert(preview.moves == moves_before_exit && preview.bounds.y == top);
  preview.size_.w = 480;
  preview.RepositionPopup();
  assert(preview.bounds.y == top && preview.bounds.width == 480);
  preview.HideInstantly();
  preview.size_.w = 236;
  preview.RepositionPopup();
  assert(preview.bounds.y == bottom);
  preview.page.h = 90;
  preview.position_.top = 46;
  preview.RepositionPopup();
  preview.CheckMove(x, 160, 176);
  assert(!preview.ordinary_moves);
}
int main() {
  check(true, false, true);
  check(true, false, true, true);
  check(true, true, false);
  check(false, false, false);
}
"""
        with tempfile.TemporaryDirectory(prefix='ardia-link-preview-') as directory:
            binary = Path(directory) / 'preview'
            subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++20', '-Wall', '-Wextra', '-Werror',
                            '-x', 'c++', '-', '-o', str(binary)], input=probe, text=True, check=True, timeout=30)
            subprocess.run([str(binary)], check=True, timeout=10)

    def test_a_hosted_location_bar_builds_only_the_keyword_provider(self):
        patch = (REPO / 'engine/patches/chromium-hosted-omnibox-keyword-provider-only.patch').read_text()
        self.assertIn('chromium chromium-hosted-omnibox-keyword-provider-only.patch linux,win',
                      (REPO / 'engine/patches/series').read_text().splitlines())
        self.assertIn('chromium-hosted-omnibox-keyword-provider-only.patch',
                      (REPO / 'engine/windows/accepted-patches.txt').read_text().splitlines())
        added = ''.join(line[1:] for line in patch.splitlines(keepends=True)
                        if line.startswith('+') and not line.startswith('+++'))
        self.assertIn('is_popup_mode_ && browser_ &&\n'
                      '              browser_->GetType() == BrowserWindowInterface::TYPE_NORMAL\n'
                      '          ? std::optional<int>(\n'
                      '                static_cast<int>(AutocompleteProvider::Type::kKeyword))\n'
                      '          : std::nullopt);', added)
        self.assertIn('.provider_types = provider_types.value_or(\n'
                      '          AutocompleteClassifier::DefaultOmniboxProviders())', added)
        self.assertIn('std::optional<int> provider_types = std::nullopt);', added)

    def test_a_hosted_page_draws_no_contents_separator_above_its_page(self):
        patch = (REPO / 'engine/patches/chromium-linux-hosted-browser-windows.patch').read_text()
        self.assertNotIn(
            'browser_view_tabbed_layout_impl.cc',
            patch,
            'the series base archive has no copy of the tabbed layout, so the fix stays in files it holds',
        )
        view = re.search(
            r'(?ms)^\+\+\+ b/chrome/browser/ui/views/frame/browser_view\.cc\n(.*?)(?=^--- |\Z)',
            patch,
        )
        self.assertIsNotNone(view, 'the hosted-window patch changes BrowserView')
        hunk = view.group(1)
        added = '\n'.join(line[1:] for line in hunk.splitlines() if line.startswith('+'))
        self.assertIn('extern bool g_ardia_linux_hosts_normal_windows;', added)
        self.assertIn(
            '  void OnViewLayoutInvalidated(views::View* observed_view) override {\n'
            '    view_->SetShouldShowTopSeparator(false);\n'
            '  }',
            added,
            'the separator is turned off in the same invalidation that turned it on, before the view lays out',
        )
        self.assertIn(
            '  multi_contents_view_ = AddChildView(std::move(multi_contents_view));\n'
            '+#if BUILDFLAG(IS_LINUX)\n'
            '+  if (g_ardia_linux_hosts_normal_windows && GetIsNormalType()) {\n'
            '+    new ArdiaLinuxHostedSeparatorSuppressor(multi_contents_view_);\n'
            '+  }',
            hunk,
            'only app-hosted normal windows watch their multi-contents view',
        )
        self.assertNotIn('DeprecatedLayoutImmediately', added, 'no second layout per pass')

    def test_a_hosted_window_builds_its_content_setting_icons_on_demand(self):
        name = 'chromium-hosted-location-bar-children-on-demand.patch'
        patch = (REPO / 'engine/patches' / name).read_text()
        self.assertIn(f'chromium {name} linux,win', (REPO / 'engine/patches/series').read_text().splitlines())
        self.assertIn(name, (REPO / 'engine/windows/accepted-patches.txt').read_text().splitlines())
        self.assertEqual(
            re.findall(r'(?m)^\+\+\+ b/(\S+)', patch),
            [
                'chrome/browser/ui/views/location_bar/location_bar_view.h',
                'chrome/browser/ui/views/location_bar/location_bar_view.cc',
                'chrome/browser/ui/views/location_bar/content_setting_image_view.h',
                'chrome/browser/ui/views/location_bar/content_setting_image_view.cc',
                'chrome/browser/ui/views/location_bar/BUILD.gn',
            ],
        )
        self.assertIn('+      "//chrome/browser/ui/window_feature_controller",', patch)
        self.assertFalse(
            [line for line in patch.splitlines() if line[:1] in '+-' and 'page_action_container' in line],
            'page actions bind to the tab controller and stay built in Init',
        )
        after = '\n'.join(
            line[1:] for line in patch.splitlines() if line[:1] in ('+', ' ') and not line.startswith('+++')
        )
        self.assertNotIn('g_ardia_', after, 'Linux and Windows share one rule')
        self.assertIn(
            '  if (!browser_ ||\n'
            '      browser_->GetType() != BrowserWindowInterface::TYPE_NORMAL ||\n'
            '      WindowFeatureController::From(browser_.get())\n'
            '          ->CanSupportWindowFeature(\n'
            '              WindowFeatureController::WindowFeature::kFeatureLocationBar)) {\n'
            '    BuildContentSettingViews();\n'
            '  }',
            after,
            'only a normal window that can never show its location bar waits',
        )
        self.assertIn(
            '      CONTEXT_OMNIBOX_PRIMARY, views::style::STYLE_PRIMARY);\n'
            '  size_t index = ',
            after,
            'the icons keep the label font Init gave them',
        )
        unbuilt = after[after.index('  if (!unbuilt_content_setting_models_.empty()) {'):]
        unbuilt = unbuilt[: unbuilt.index('    return visibility_changed;\n  }')]
        self.assertEqual(
            re.findall(r'->Update\(|->UpdateFromModel\(\)', unbuilt),
            ['->Update(', '->Update(', '->UpdateFromModel()'],
            'each model updates once a pass: the icon reads the model the pass already updated',
        )
        self.assertIn(
            '      if (!ContentSettingImageModel::IsLeftHandSideIndicatorEnabled(\n'
            '              model->image_type())) {\n'
            '        model->Update(contents);\n'
            '        any_visible |= model->is_visible();\n',
            unbuilt,
            'a model outside the permission dashboard updates with the page being shown',
        )
        self.assertIn('    if (any_visible) {\n      BuildContentSettingViews();\n', unbuilt, 'only a visible model builds the icons')
        self.assertNotIn('v->Update()', unbuilt)
        self.assertIn(
            '  content_setting_image_model_->Update(force_hide ? nullptr : web_contents);\n'
            '  UpdateFromModel();\n'
            '}\n'
            '\n'
            'void ContentSettingImageView::UpdateFromModel() {\n'
            '  content::WebContents* web_contents =\n'
            '      delegate_->GetContentSettingWebContents();\n',
            after,
        )
        self.assertIn('GetPermissionDashboardController()->Update(model.get())', unbuilt)
        self.assertIn('GetIndexOf(selected_keyword_view_.get()).value() + 1', after)
        self.assertLess(
            patch.index('unbuilt_content_setting_models_;'),
            patch.index('permission_dashboard_controller_;'),
            'the models outlive the dashboard controller that points at one',
        )

    def test_app_host_wires_v2_api_never_dlcloses_and_hooks_lifecycle(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        self.assertIn('dlopen(library_path.value().c_str(), RTLD_NOW | RTLD_LOCAL)', host)
        self.assertNotIn('dlclose(', host)
        for symbol in (
            'ARDIA_APP_START_SYMBOL',
            'ARDIA_APP_ABI_VERSION_SYMBOL',
            'ARDIA_APP_STOP_SYMBOL',
            'ARDIA_APP_START_FAILURE_TEXT_SYMBOL',
        ):
            self.assertIn(symbol, host)
        for slot in (
            '&ApiSetEventSink',
            '&ApiHostCall',
            '&ApiEngineCall',
            '&ApiTestGateRefusal',
            '&ApiPostTask',
            '&ApiWatchFd',
            '&ApiUnwatchFd',
            '&ApiDisplay',
            '&ApiAttachWindow',
            '&ApiDetachWindow',
            '&ApiSetQuestionHandler',
            '&ApiSetDisplayDispatch',
        ):
            self.assertIn(slot, host)
        self.assertIn('CallIntoApp(stop_fn_)', host)
        observer_h = (REPO / 'engine/desktop/src/ardia/desktop/ac_desktop_tab_observer.h').read_text()
        self.assertIn('blocked_content::UrlListManager::Observer', observer_h)
        self.assertNotIn('PopupBlockerTabHelper::Observer', host)
        self.assertNotIn('PopupBlockerTabHelper::Observer', observer_h)
        self.assertIn('#include "chrome/browser/lifetime/application_lifetime.h"', host)
        self.assertIn('#include "components/find_in_page/find_types.h"', host)
        self.assertIn('TabStripModelChange::kReplaced', host)
        self.assertIn('g_ardia_linux_hosts_normal_windows = true;', host)
        self.assertIn('g_ardia_linux_frame_view = &CreateLinuxHostedFrameView;', host)
        self.assertIn('g_ardia_linux_before_shutdown = &StopLinuxAppHost;', host)
        self.assertIn('g_ardia_linux_defer_quit =', host)
        self.assertIn('SendSecretJson(ardia::Secret(', host)
        self.assertIn('DesktopPrivateSessions::Get()->Release(', host)
        self.assertIn('ResolveDesktopProfile(\n        profile_name, false,', host)

        x11_host = (LINUX / 'ac_linux_x11_host.cc').read_text()
        self.assertIn('ReparentWindow', x11_host)
        self.assertIn('.Sync()', x11_host)
        self.assertIn('X11WindowIsDescendantOf', x11_host)
        self.assertIn('ConfigureWindow', x11_host)
        self.assertIn('ARDIA_ENGINE_SURFACE_X11', x11_host)
        self.assertIn('ARDIA_ENGINE_SURFACE_WAYLAND', x11_host)

        fd_watch = (LINUX / 'ac_linux_fd_watch.cc').read_text()
        self.assertIn('g_source_new', fd_watch)
        self.assertIn('G_IO_HUP | G_IO_ERR | G_IO_NVAL', fd_watch)
        self.assertIn('ReadyBitsFromPollEvents', fd_watch)
        self.assertIn('PollReadyBits', fd_watch)

        linux_host = (LINUX / 'ac_linux_host.cc').read_text()
        self.assertIn('ardiacore::PrepareLinuxAppHost();', linux_host)
        self.assertIn('if (ardiacore::StartLinuxAppHost()) return;', linux_host)
        self.assertIn('ardiacore::StopLinuxAppHost();', linux_host)
        self.assertLess(
            linux_host.index('g_ardia_linux_unhandled_key ='),
            linux_host.index('if (ardiacore::StartLinuxAppHost()) return;'),
        )
        self.assertLess(
            linux_host.index('ardia::SetLinuxOpenUrlsSink('),
            linux_host.index('if (ardiacore::StartLinuxAppHost()) return;'),
        )

        patch = (REPO / 'engine/patches/chromium-ardia-linux-layer.patch').read_text()
        self.assertIn('ardia::AddLinuxParts(this);', patch)
        self.assertIn('ardia::PrepareLinuxHost();', patch)
        self.assertIn('ardia::StartLinuxHost();', patch)
        self.assertIn('ardia::StopLinuxHost();', patch)
        self.assertIn('g_ardia_linux_before_shutdown', patch)
        self.assertIn('g_ardia_linux_defer_quit', patch)

        hosted_patch = (REPO / 'engine/patches/chromium-linux-hosted-browser-windows.patch').read_text()
        self.assertIn('g_ardia_linux_hosts_normal_windows', hosted_patch)
        self.assertIn('g_ardia_linux_frame_view', hosted_patch)
        self.assertIn('chromium-linux-hosted-browser-windows.patch linux', (REPO / 'engine/patches/series').read_text())

        build = (LINUX / 'BUILD.gn').read_text()
        for entry in (
            '"ac_linux_app_core.cc"',
            '"ac_linux_app_host.cc"',
            '"ac_linux_fd_watch.cc"',
            '"ac_linux_hosted_frame_view.cc"',
            '"ac_linux_hosted_frame_view.h"',
            '"ac_linux_x11_host.cc"',
            '"public/ardia_engine_api.h"',
            '"//chrome/browser/ui/views/frame:browser_frame_view"',
            '"//components/keep_alive_registry"',
            '"//ui/base:ozone_buildflags"',
            '"//ui/gfx/x"',
            '"//build/config/linux:glib"',
        ):
            self.assertIn(entry, build)

    def test_closing_a_tab_runs_unload_handlers_without_prompt_and_wires_deadline_delete(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()

        def body(signature):
            start = host.index(signature)
            return host[start:host.index('\n  }\n', start)]

        close = re.sub(r'\s+', ' ', body('  base::DictValue CloseTab(const base::DictValue& args) {'))
        self.assertIn('return core_.CloseTab( key, true,', close)
        delegate = re.sub(r'\s+', ' ', body('  DesktopTabObserverDelegate ObserverDelegate() {'))
        self.assertIn('delegate.delete_closed_tab = base::BindRepeating( &LinuxAppHost::DeleteClosedTab, base::Unretained(this))', delegate)
        delete = body('  void DeleteClosedTab(content::WebContents* contents) {')
        self.assertIn('core_.DeleteClosedTab(contents);', delete)
        host_core = (REPO / 'engine/desktop/src/ardia/desktop/ac_desktop_host_core.cc').read_text()
        shared_close = host_core[host_core.index('base::DictValue DesktopHostCore::CloseTab('):host_core.index('void DesktopHostCore::DeleteClosedTab(')]
        self.assertIn('if (allow_before_unload) {', shared_close)
        self.assertIn('contents->NeedToFireBeforeUnloadOrUnloadEvents()', shared_close)
        self.assertIn('observer->CloseAfterUnloadHandlers(', shared_close)


PEEK_LIFECYCLE_PRELUDE = r'''
#include <cctype>
#include <cstdlib>
#include <iomanip>
#include <set>
#include <sstream>
#include "base/values.h"
#include "ardia/linux/ac_linux_page_messages.h"
#include "ardia/linux/ac_linux_link_gesture.h"
#include "ardia/linux/ac_linux_link_tabs.h"
namespace base {
enum { JSON_PARSE_RFC = 0 };
template <class F, class First, class... A> auto RunBound(F& f, First&& first, A&&... a) {
  if constexpr (std::is_member_function_pointer_v<F>) { if (auto* self = first.get()) (self->*f)(std::forward<A>(a)...); }
  else return f(std::forward<First>(first), std::forward<A>(a)...);
}
template <class F, class... B> auto BindOnce(F f, B... b) { return [f = std::move(f), ...b = std::move(b)](auto&&... a) mutable { return RunBound(f, std::move(b)..., std::forward<decltype(a)>(a)...); }; }
inline int Milliseconds(int ms) { return ms; }
inline std::string EncodeJson(const Value& v) {
  if (v.is_none()) return "null";
  if (v.is_bool()) return v.GetBool() ? "true" : "false";
  if (v.is_int()) return std::to_string(static_cast<int>(v.GetDouble()));
  if (v.is_double()) { std::ostringstream o; o << std::setprecision(17) << v.GetDouble(); return o.str(); }
  if (v.is_string()) return "\"" + v.GetString() + "\"";
  std::string o = v.is_dict() ? "{" : "["; bool comma = false;
  if (v.is_dict()) { for (const auto [k, item] : v.GetDict()) { if (comma) o += ','; comma = true; o += "\"" + k + "\":" + EncodeJson(item); } }
  else { for (const auto& item : v.GetList()) { if (comma) o += ','; comma = true; o += EncodeJson(item); } }
  return o + (v.is_dict() ? "}" : "]");
}
struct JSONWriter { static bool Write(const Value& v, std::string* o) { *o = EncodeJson(v); return true; } };
struct JsonParser {
  std::string_view t; size_t p = 0;
  void Skip() { while (p < t.size() && std::isspace(static_cast<unsigned char>(t[p]))) ++p; }
  std::optional<std::string> Str() {
    if (p >= t.size() || t[p] != '"') return std::nullopt;
    ++p; std::string o;
    while (p < t.size() && t[p] != '"') { if (t[p] == '\\' && p + 1 < t.size()) ++p; o += t[p++]; }
    if (p >= t.size()) return std::nullopt;
    ++p; return o;
  }
  std::optional<Value> Val(int d) {
    if (d <= 0) return std::nullopt;
    Skip(); if (p >= t.size()) return std::nullopt;
    if (t[p] == '"') { auto s = Str(); return s ? std::optional<Value>(Value(std::move(*s))) : std::nullopt; }
    if (t[p] == '{') {
      ++p; DictValue m; Skip();
      if (p < t.size() && t[p] == '}') { ++p; return Value(std::move(m)); }
      while (true) {
        Skip(); auto k = Str(); if (!k) return std::nullopt;
        Skip(); if (p >= t.size() || t[p] != ':') return std::nullopt;
        ++p; auto v = Val(d - 1); if (!v) return std::nullopt;
        m.Set(std::move(*k), std::move(*v)); Skip();
        if (p < t.size() && t[p] == ',') { ++p; continue; }
        if (p < t.size() && t[p] == '}') { ++p; return Value(std::move(m)); }
        return std::nullopt;
      }
    }
    if (t.substr(p, 4) == "true") { p += 4; return Value(true); }
    if (t.substr(p, 5) == "false") { p += 5; return Value(false); }
    if (t.substr(p, 4) == "null") { p += 4; return Value(); }
    char* end = nullptr; double n = std::strtod(t.data() + p, &end);
    if (end == t.data() + p) return std::nullopt;
    p = static_cast<size_t>(end - t.data()); return Value(n);
  }
};
struct JSONReader {
  static std::optional<Value> Read(std::string_view j, int, int d) {
    JsonParser s{j, 0}; auto v = s.Val(d); s.Skip(); return v && s.p == j.size() ? std::move(v) : std::nullopt;
  }
};
}
namespace gfx { struct PointF { float x_ = 0, y_ = 0; PointF() = default; PointF(float x, float y) : x_(x), y_(y) {} float x() const { return x_; } float y() const { return y_; } }; }
struct SentTabEvent { std::string key, name; base::DictValue data; };
struct DesktopTabObserverDelegate { std::function<void(std::string, std::string, base::DictValue)> on_send; };
namespace ardia::desktop {
struct DesktopTabThemeSample { std::string color, source; };
struct DesktopPrivateSessions {
  bool closed = false;
  static DesktopPrivateSessions* Get() { static DesktopPrivateSessions s; return &s; }
  std::optional<std::string> NameForOffer(Profile*, const std::string& name) const { return closed ? std::nullopt : std::optional(name); }
};
struct DesktopOpenedTab { base::DictValue payload; std::string opener_key; bool foreground = false, foreign = false, popup = false; };
class DesktopTabObserver {
 public:
  static std::map<content::WebContents*, std::unique_ptr<DesktopTabObserver>>& All() { static std::map<content::WebContents*, std::unique_ptr<DesktopTabObserver>> a; return a; }
  static DesktopTabObserver* FromWebContents(content::WebContents* c) { auto i = All().find(c); return i == All().end() ? nullptr : i->second.get(); }
  static DesktopTabObserver* Attach(content::WebContents* c, std::string k, DesktopTabObserverDelegate d) {
    if (!c) return nullptr;
    auto o = std::make_unique<DesktopTabObserver>(); o->k_ = std::move(k); o->d_ = std::move(d);
    auto* r = o.get(); All()[c] = std::move(o); return r;
  }
  static int TabIdOf(content::WebContents*) { return 1; }
  const std::string& key() const { return k_; }
  bool closed_by_host() const { return false; }
  void ReleaseKey() { k_.clear(); }
  void SetSampledTheme(std::optional<DesktopTabThemeSample> sample, content::WeakDocumentPtr document) {
    assert(document.AsRenderFrameHostIfValid());
    themes.push_back(sample ? sample->color + " " + sample->source : "none");
  }
  std::vector<std::string> themes;
  void Send(std::string_view n, base::DictValue v) { if (!k_.empty() && d_.on_send) d_.on_send(k_, std::string(n), std::move(v)); }
 private: std::string k_; DesktopTabObserverDelegate d_;
};
}
using AppTabObserver = ardia::desktop::DesktopTabObserver;
using Browser = BrowserWindowInterface;
enum class TabRemovedReason { kDeleted, kInsertedIntoOtherTabStrip };
struct TabStripModelChange {
  enum Type { kReplaced, kInserted, kRemoved };
  struct Replace { content::WebContents* old_contents; content::WebContents* new_contents; };
  struct InsertedEntry { content::WebContents* contents; int index; };
  struct Insert { std::vector<InsertedEntry> contents; };
  struct RemovedEntry { content::WebContents* contents; TabRemovedReason remove_reason; };
  struct Remove { std::vector<RemovedEntry> contents; };
  Type kind = kReplaced; Replace replace_data{}; Insert insert_data{}; Remove remove_data{};
  Type type() const { return kind; }
  const Replace* GetReplace() const { return &replace_data; }
  const Insert* GetInsert() const { return &insert_data; }
  const Remove* GetRemove() const { return &remove_data; }
};
struct TabStripSelectionChange { content::WebContents* new_contents = nullptr; };
struct TabStripModelObserver {
  virtual ~TabStripModelObserver() = default;
  virtual void OnTabStripModelChanged(TabStripModel*, const TabStripModelChange&, const TabStripSelectionChange&) {}
  static void StopObservingAll(TabStripModelObserver*) {}
};
namespace ardiacore {
double g_now = 10.0;
double Now() { return g_now; }
struct LinuxTheme { using Sample = std::pair<std::string, std::string>; };
struct LinuxPageDocumentBudget {
  LinuxPageMessageBudget budget, now_playing, link_click;
  static LinuxPageDocumentBudget* GetOrCreateForCurrentDocument(content::RenderFrameHost* f) { static std::map<content::RenderFrameHost*, LinuxPageDocumentBudget> m; return &m[f]; }
};
struct LinuxPageChannelHooks {
  base::RepeatingCallback<bool()> visible;
  base::RepeatingCallback<bool(std::string, base::Value)> emit;
  base::RepeatingCallback<bool(std::optional<LinuxTheme::Sample>, content::WeakDocumentPtr)> theme;
  base::RepeatingCallback<std::optional<gfx::PointF>(gfx::PointF)> shell_point;
  base::RepeatingCallback<bool()> peeks_other_sites;
  base::RepeatingCallback<void(base::DictValue)> swipe;
};
struct LinuxPageDropTrack { void Remove() {} void Detach() {} };
LinuxPageOptions& Options() { static base::NoDestructor<LinuxPageOptions> o; return *o; }
LinuxLinkGestureGate& Gate() { static LinuxLinkGestureGate g; return g; }
bool Scriptable(content::RenderFrameHost* f) { const GURL& u = f->GetLastCommittedURL(); return u.SchemeIsHTTPOrHTTPS() || u.SchemeIsFile(); }
std::string Json(const base::Value& v) { std::string j; base::JSONWriter::Write(v, &j); return j; }
bool LinuxAutoplayBlocked(const GURL&, Profile*) { return false; }
void FollowLinuxAutoplay(content::WebContents*, base::RepeatingClosure) {}
class LinuxPageChannel;
std::set<LinuxPageChannel*>& Channels() { static base::NoDestructor<std::set<LinuxPageChannel*>> c; return *c; }
class LinuxPageChannel : public content::WebContentsObserver {
 public:
  explicit LinuxPageChannel(content::WebContents* c) : content::WebContentsObserver(c), contents_(c), surface_(reinterpret_cast<uintptr_t>(c)) { Channels().insert(this); }
  ~LinuxPageChannel() override { Channels().erase(this); Gate().Forget(surface_); }
  static std::map<content::WebContents*, std::unique_ptr<LinuxPageChannel>>& Instances() { static std::map<content::WebContents*, std::unique_ptr<LinuxPageChannel>> i; return i; }
  static LinuxPageChannel* FromWebContents(content::WebContents* c) { auto it = Instances().find(c); return it == Instances().end() ? nullptr : it->second.get(); }
  static LinuxPageChannel* GetOrCreate(content::WebContents* c) { auto& s = Instances()[c]; if (!s) s = std::make_unique<LinuxPageChannel>(c); return s.get(); }
  bool has_hooks() const { return hooks_.has_value(); }
  void NoteActivatingInput() { activating_input_at_ = Now(); }
  uintptr_t surface() const { return surface_; }
  void SetCurrentFrame(content::RenderFrameHost* f) { receivers_.current = f; }
  void Attach(LinuxPageChannelHooks hooks);
  void Detach();
  void LetGo();
  void PushOptions();
  void RefreshPageConfig() {}
  void Post(const std::string& kind, const std::string& json);
  uint64_t PlainClick() const;
  static bool TakePlainClick(uint64_t click);
  LinuxLinkTabMatch MatchLinkTab(std::string_view first_url, std::string_view current_url, bool hidden, int tries, bool in_place);
  void WebContentsDestroyed() override;
 private:
  content::WebContents& GetWebContents() { return *contents_; }
  const content::WebContents& GetWebContents() const { return *contents_; }
  void ForgetDocument() { scroll_.reset(); selection_ = base::Value(); message_document_ = {}; }
  bool CurrentMainDocument(const content::WeakDocumentPtr& d) { auto* f = d.AsRenderFrameHostIfValid(); return f && f == GetWebContents().GetPrimaryMainFrame(); }
  void Call(content::RenderFrameHost* f, const std::string& k, const std::string& j) { if (f && f->IsRenderFrameLive() && f->IsActive() && Scriptable(f)) f->calls.emplace_back(k, j); }
  void NoteVideo(content::RenderFrameHost&, const base::Value&) {}
  bool PeeksOtherSites() const;
  void Greet(content::RenderFrameHost& frame);
  void Accept(content::RenderFrameHost& frame, LinuxPageMessage message);
  void Follow(content::RenderFrameHost& frame, const std::string& url, const std::string& reason);
  void Peek(content::RenderFrameHost& frame, const base::DictValue& data);
  void LinkDrop(const std::string& spec);
  struct ReceiverStub { content::RenderFrameHost* current = nullptr; content::RenderFrameHost& CurrentTargetFrame() { return *current; } };
  content::WebContents* contents_;
  uintptr_t surface_;
  ReceiverStub receivers_;
  std::optional<LinuxPageChannelHooks> hooks_;
  bool let_go_ = false;
  LinuxTrustedInputs trusted_inputs_;
  LinuxNewTabLinks new_tab_links_;
  double activating_input_at_ = -1;
  std::optional<std::string> scroll_;
  base::Value selection_;
  content::WeakDocumentPtr message_document_;
  LinuxPageDropTrack* drop_track_ = nullptr;
  base::WeakPtrFactory<LinuxPageChannel> weak_factory_{this};
};
__CHANNEL_METHODS__
std::map<content::WebContents*, bool>& HostShownMap() { static std::map<content::WebContents*, bool> s; return s; }
std::optional<bool> ShownByHost(content::WebContents* c) { auto i = HostShownMap().find(c); return i == HostShownMap().end() ? std::nullopt : std::optional<bool>(i->second); }
void NoteTabShownByHost(content::WebContents* c, bool s) { HostShownMap()[c] = s; }
void NoteTabInShownSlot(content::WebContents*) {}
struct ExtensionWindowsStub { void KeyBound(const std::string&) {} void StopActivations() {} };
struct BrowserObservationStub { void Reset() {} };
constexpr int FROM_HERE = 0;
std::string StringArg(const base::DictValue& args, std::string_view key) { const std::string* text = args.FindString(key); return text ? *text : std::string(); }
struct TaskRunnerStub {
  std::vector<std::function<void()>> waiting;
  template <class F> void PostDelayedTask(int, F f, int ms) { assert(ms == kLinuxLinkTabRetryMs); auto held = std::make_shared<F>(std::move(f)); waiting.push_back([held] { (*held)(); }); }
  int RunAll() { int rounds = 0; while (!waiting.empty()) { ++rounds; g_now += kLinuxLinkTabRetryMs / 1000.0; for (auto& task : std::exchange(waiting, {})) task(); } return rounds; }
};
struct DesktopHostCoreStub {
  content::WebContents* offered = nullptr;
  int expired = 0;
  content::WebContents* FindOfferedInOffers(std::string_view) const { return offered; }
  void ExpireOffer(int) { ++expired; }
  std::map<std::string, content::WebContents*> tabs;
  bool fail_rebind_lookup = false;
  bool creating_tab() const { return false; }
  bool moving_tab() const { return false; }
  void ClearBrowsers() {}
  void ReplaceTabContents(content::WebContents* o, content::WebContents* n, bool shown, DesktopTabObserverDelegate d, base::OnceCallback<void(content::WebContents*, bool)> sync) {
    if (!o || !n || o == n) return;
    AppTabObserver* obs = AppTabObserver::FromWebContents(o);
    if (!obs || obs->key().empty()) return;
    const std::string key = obs->key();
    obs->ReleaseKey();
    if (!fail_rebind_lookup) { tabs[key] = n; AppTabObserver::Attach(n, key, std::move(d)); }
    else { tabs.erase(key); }
    if (sync) std::move(sync).Run(n, shown);
  }
  void HandleTabRemoved(Browser* b, const TabStripModelChange::Remove& r, base::RepeatingCallback<void(Browser*, const std::string&)> hide) {
    for (const auto& e : r.contents) {
      if (e.remove_reason != TabRemovedReason::kDeleted) continue;
      AppTabObserver* obs = AppTabObserver::FromWebContents(e.contents);
      if (!obs || obs->key().empty()) continue;
      const std::string key = obs->key();
      if (hide) hide.Run(b, key);
      obs->ReleaseKey();
      if (auto it = tabs.find(key); it != tabs.end() && it->second == e.contents) tabs.erase(it);
    }
  }
};
class LinuxAppHost : public TabStripModelObserver {
 public:
  struct HostedBrowser { std::string shown; };
  std::map<Browser*, HostedBrowser> hosted_;
  DesktopHostCoreStub core_;
  ExtensionWindowsStub extension_windows_;
  BrowserObservationStub browser_observation_;
  LinuxPeekSiteTabs peek_site_tabs_;
  std::vector<SentTabEvent> sent_events;
  std::vector<base::DictValue> offers;
  TaskRunnerStub runner;
  TaskRunnerStub* ui_task_runner_ = &runner;
  void Emit(std::string_view topic, base::DictValue payload) { assert(topic == "tab.opened"); offers.push_back(std::move(payload)); }
  std::function<void(const SentTabEvent&)> on_event_hook;
  DesktopTabObserverDelegate ObserverDelegate() {
    return {[this](std::string k, std::string n, base::DictValue v) {
      sent_events.push_back({std::move(k), std::move(n), std::move(v)});
      if (on_event_hook) on_event_hook(sent_events.back());
    }};
  }
  content::WebContents* FindTab(const std::string& k) const { auto i = core_.tabs.find(k); return i == core_.tabs.end() ? nullptr : i->second; }
  Browser* BrowserOf(content::WebContents* c) const { for (const auto& [b, h] : hosted_) for (auto* t : b->strip.tabs) if (t == c) return b; return nullptr; }
  Browser* OwnerOf(TabStripModel* m) const { for (const auto& [b, h] : hosted_) if (&b->strip == m) return b; return nullptr; }
  void HidePage(Browser*, HostedBrowser& h, bool) { h.shown.clear(); }
  std::vector<Browser*> hold_syncs;
  void SyncCliHoldOf(Browser* b) { hold_syncs.push_back(b); }
  void NoteOpenedTab(Browser*, TabStripModel*, content::WebContents*, int, bool) {}
  void ReleaseTabsInApp(TabStripModel*) {}
  void InvalidateWeakPtrsForTest() { weak_factory_.InvalidateWeakPtrs(); }
  void RegisterTab(Browser* b, content::WebContents* c, const std::string& k, bool shown) {
    b->strip.tabs.push_back(c); core_.tabs[k] = c; hosted_[b]; AttachTab(c, k);
    if (shown) { hosted_[b].shown = k; NoteTabShownByHost(c, true); }
  }
__HOST_METHODS__
 private:
  base::WeakPtrFactory<LinuxAppHost> weak_factory_{this};
};
}
'''


PEEK_LIFECYCLE_TESTS = r'''
using namespace ardiacore;
static void ClickRelease(content::WebContents& tab, int flags, LinuxLinkPoint point = {42, 84}) {
  auto* ch = LinuxPageChannel::FromWebContents(&tab);
  assert(ch);
  g_now += 1.0;
  Gate().NotePress(ch->surface());
  Gate().NoteRelease(ch->surface(), flags, g_now, point);
}
static void SendMsg(content::WebContents& tab, const std::string& kind, const std::string& json) {
  auto* ch = LinuxPageChannel::FromWebContents(&tab);
  assert(ch);
  ch->SetCurrentFrame(&tab.frame);
  g_now += 0.1;
  ch->Post(kind, json);
}
static std::string LastCall(const content::RenderFrameHost& frame, const std::string& kind) {
  for (auto it = frame.calls.rbegin(); it != frame.calls.rend(); ++it) {
    if (it->first == kind) return it->second;
  }
  return {};
}
static void ResetGlobals() {
  LinuxPageChannel::Instances().clear();
  AppTabObserver::All().clear();
  HostShownMap().clear();
  ConfigureLinuxPageLinks(base::DictValue().Set("peek", "shift").Set("split", "altShift"));
  g_now = 10.0;
}
static void TestShiftClicksFromOnePage() {
  ResetGlobals();
  Profile profile;
  LinuxAppHost host;
  Browser browser(&profile);
  content::WebContents source(&profile);
  ConfigureLinuxPageLinks(base::DictValue().Set("peek", "off"));
  host.RegisterTab(&browser, &source, "source", true);
  assert(LastCall(source.frame, "peekConfig").find("\"modifier\":\"off\"") != std::string::npos);
  host.ConfigurePageLinks(base::DictValue().Set("peek", "shift"));
  assert(LastCall(source.frame, "peekConfig").find("\"modifier\":\"shift\"") != std::string::npos);
  auto click = [&](const char* url, LinuxLinkPoint point) {
    ClickRelease(source, kLinuxLinkShift, point);
    SendMsg(source, "peek", Json(base::Value(base::DictValue().Set("url", url).Set("key", "shift"))));
    assert(host.sent_events.size() == 1);
    auto& event = host.sent_events.front();
    assert(event.key == "source" && event.name == "openWindow");
    std::puts(Json(base::Value(std::move(event.data))).c_str());
    host.sent_events.clear();
  };
  click("https://example.com/", {120, 70});
  click("https://example.org/", {900, 640});
  LinuxPageChannel::Instances().clear();
}
static void TestAttachConfigAndOptionalHooks() {
  ResetGlobals();
  Profile profile; LinuxAppHost host; Browser b1(&profile), b2(&profile);
  content::WebContents t1(&profile), t2(&profile);
  host.RegisterTab(&b1, &t1, "k1", true);
  host.RegisterTab(&b2, &t2, "k2", true);
  assert(LastCall(t1.frame, "peekConfig").find("\"modifier\":\"shift\"") != std::string::npos);
  SendMsg(t1, "hello", "{}");
  SendMsg(t1, "theme", "{\"color\":\"#112233\",\"source\":\"meta\"}");
  assert(AppTabObserver::FromWebContents(&t1)->themes == std::vector<std::string>{"#112233 meta"});
  assert(AppTabObserver::FromWebContents(&t2)->themes.empty());
  SendMsg(t1, "theme", "null");
  assert(AppTabObserver::FromWebContents(&t1)->themes.back() == "none");
  SendMsg(t1, "scroll", "{\"state\":\"down\"}");
  SendMsg(t1, "selection", "{\"text\":\"hi\"}");
  assert(host.sent_events.empty());
  ClickRelease(t1, kLinuxLinkShift);
  SendMsg(t1, "peek", "{\"url\":\"https://example.com/p1\",\"key\":\"shift\"}");
  assert(host.sent_events.size() == 1 && host.sent_events[0].key == "k1" && host.sent_events[0].name == "openWindow");
  assert(*host.sent_events[0].data.FindString("disposition") == "peek" && host.sent_events[0].data.FindBool("userGesture") == true);
  ClickRelease(t2, kLinuxLinkAlt | kLinuxLinkShift);
  SendMsg(t2, "peek", "{\"url\":\"https://example.com/s2\",\"key\":\"altShift\"}");
  assert(host.sent_events.size() == 2 && host.sent_events[1].key == "k2" && *host.sent_events[1].data.FindString("disposition") == "split");
  auto cfg = ConfigureLinuxPageLinks(base::DictValue().Set("peek", "alt").Set("split", "altShift"));
  assert(*cfg.FindString("peek") == "alt");
  assert(LastCall(t1.frame, "peekConfig").find("\"modifier\":\"alt\"") != std::string::npos);
  assert(LastCall(t2.frame, "peekConfig").find("\"modifier\":\"alt\"") != std::string::npos);
  ClickRelease(t1, kLinuxLinkAlt);
  SendMsg(t2, "peek", "{\"url\":\"https://example.com/hijack\",\"key\":\"alt\"}");
  assert(host.sent_events.size() == 2);
  SendMsg(t1, "peek", "{\"url\":\"https://example.com/a1\",\"key\":\"alt\"}");
  assert(host.sent_events.size() == 3 && host.sent_events[2].key == "k1" && *host.sent_events[2].data.FindString("disposition") == "peek");
  host.hosted_[&b1].shown.clear();
  t1.frame.calls.clear();
  ClickRelease(t1, kLinuxLinkAlt);
  SendMsg(t1, "peek", "{\"url\":\"https://example.com/hidden\",\"key\":\"alt\"}");
  assert(host.sent_events.size() == 3 && !t1.frame.calls.empty() && t1.frame.calls.back().first == "peekRefused");
  LinuxPageChannel::Instances().clear();
}
static void TestReplaceTabContentsAcrossHookSwap() {
  ResetGlobals();
  ConfigureLinuxPageLinks(base::DictValue().Set("peek", "alt").Set("split", "altShift"));
  Profile profile; LinuxAppHost host; Browser b1(&profile);
  content::WebContents old_tab(&profile), new_tab(&profile);
  host.RegisterTab(&b1, &old_tab, "k1", true);
  ClickRelease(old_tab, kLinuxLinkAlt);
  b1.strip.tabs[0] = &new_tab;
  TabStripModelChange change; change.kind = TabStripModelChange::kReplaced; change.replace_data = {&old_tab, &new_tab};
  host.OnTabStripModelChanged(&b1.strip, change, {});
  assert(host.hold_syncs == std::vector<Browser*>{&b1});
  assert(!LinuxPageChannel::FromWebContents(&old_tab)->has_hooks() && LinuxPageChannel::FromWebContents(&new_tab)->has_hooks());
  assert(LastCall(new_tab.frame, "peekConfig").find("\"modifier\":\"alt\"") != std::string::npos);
  old_tab.frame.calls.clear();
  SendMsg(old_tab, "peek", "{\"url\":\"https://example.com/stale\",\"key\":\"alt\"}");
  assert(host.sent_events.empty() && old_tab.frame.calls.empty());
  SendMsg(new_tab, "peek", "{\"url\":\"https://example.com/forged\",\"key\":\"alt\"}");
  assert(host.sent_events.empty());
  ClickRelease(new_tab, kLinuxLinkAlt);
  SendMsg(new_tab, "peek", "{\"url\":\"https://example.com/fresh\",\"key\":\"alt\"}");
  assert(host.sent_events.size() == 1 && host.sent_events[0].key == "k1" && *host.sent_events[0].data.FindString("disposition") == "peek");
  content::WebContents dropped_tab(&profile);
  host.core_.fail_rebind_lookup = true;
  b1.strip.tabs[0] = &dropped_tab;
  host.ReplaceTabContents(&b1, &new_tab, &dropped_tab);
  assert(!LinuxPageChannel::FromWebContents(&new_tab)->has_hooks() && !LinuxPageChannel::FromWebContents(&dropped_tab));
  LinuxPageChannel::Instances().clear();
}
static void TestRemoveMoveDetachReattachAndTeardown() {
  ResetGlobals();
  ConfigureLinuxPageLinks(base::DictValue().Set("peek", "alt").Set("split", "altShift"));
  Profile profile; LinuxAppHost host; Browser b1(&profile), b2(&profile), b3(&profile), b4(&profile);
  content::WebContents tab(&profile);
  host.RegisterTab(&b1, &tab, "k1", true);
  TabStripModelChange move_out; move_out.kind = TabStripModelChange::kRemoved;
  move_out.remove_data.contents.push_back({&tab, TabRemovedReason::kInsertedIntoOtherTabStrip});
  host.OnTabStripModelChanged(&b1.strip, move_out, {});
  assert(host.hold_syncs == std::vector<Browser*>{&b1});
  assert(LinuxPageChannel::FromWebContents(&tab)->has_hooks());
  b1.strip.tabs.clear(); host.hosted_[&b1].shown.clear();
  b2.strip.tabs.push_back(&tab); host.hosted_[&b2].shown = "k1";
  ClickRelease(tab, kLinuxLinkAlt);
  SendMsg(tab, "peek", "{\"url\":\"https://example.com/moved\",\"key\":\"alt\"}");
  assert(host.sent_events.size() == 1 && host.sent_events[0].key == "k1" && *host.sent_events[0].data.FindString("disposition") == "peek");
  ClickRelease(tab, kLinuxLinkAlt);
  tab.frame.calls.clear();
  TabStripModelChange remove_del; remove_del.kind = TabStripModelChange::kRemoved;
  remove_del.remove_data.contents.push_back({&tab, TabRemovedReason::kDeleted});
  host.OnTabStripModelChanged(&b2.strip, remove_del, {});
  assert(host.hold_syncs == (std::vector<Browser*>{&b1, &b2}));
  assert(!LinuxPageChannel::FromWebContents(&tab)->has_hooks());
  SendMsg(tab, "peek", "{\"url\":\"https://example.com/after-delete\",\"key\":\"alt\"}");
  assert(host.sent_events.size() == 1 && tab.frame.calls.empty());
  SendMsg(tab, "theme", "{\"color\":\"#445566\",\"source\":\"header\"}");
  assert(AppTabObserver::FromWebContents(&tab)->themes.empty());
  host.AttachPageChannel(&tab);
  SendMsg(tab, "peek", "{\"url\":\"https://example.com/replayed\",\"key\":\"alt\"}");
  assert(host.sent_events.size() == 1);
  content::WebContents reentrant_tab(&profile);
  host.RegisterTab(&b3, &reentrant_tab, "k3", true);
  host.on_event_hook = [&](const SentTabEvent&) { host.DetachPageChannel(&reentrant_tab); reentrant_tab.InvalidateWeakPtrsForTest(); };
  ClickRelease(reentrant_tab, kLinuxLinkAlt);
  SendMsg(reentrant_tab, "peek", "{\"url\":\"https://example.com/reentrant\",\"key\":\"alt\"}");
  assert(host.sent_events.size() == 2 && !LinuxPageChannel::FromWebContents(&reentrant_tab)->has_hooks());
  host.on_event_hook = nullptr;
  auto stopped_tab = std::make_unique<content::WebContents>(&profile);
  host.RegisterTab(&b4, stopped_tab.get(), "k4", true);
  ClickRelease(*stopped_tab, kLinuxLinkAlt);
  stopped_tab->frame.calls.clear();
  host.StopWatchingBrowsers();
  host.InvalidateWeakPtrsForTest();
  assert(!LinuxPageChannel::FromWebContents(stopped_tab.get())->has_hooks());
  SendMsg(*stopped_tab, "peek", "{\"url\":\"https://example.com/stopped\",\"key\":\"alt\"}");
  assert(host.sent_events.size() == 2 && stopped_tab->frame.calls.empty());
  content::WebContents* raw_stopped = stopped_tab.get();
  stopped_tab.reset();
  LinuxPageChannel::Instances().erase(raw_stopped);
  LinuxPageChannel::Instances().clear();
}
static void TestAPageInAnAppWindowHasNoPeekKeysEvenBackFromTheCache() {
  ResetGlobals();
  Profile profile; LinuxAppHost host; Browser browser(&profile);
  content::WebContents tab(&profile);
  host.RegisterTab(&browser, &tab, "k1", true);
  const auto asks = [&](const std::string& kind) {
    tab.frame.calls.clear();
    SendMsg(tab, kind, "{}");
    return LastCall(tab.frame, "peekConfig");
  };
  for (const char* kind : {"hello", "peekHello"}) assert(asks(kind).find("\"modifier\":\"shift\"") != std::string::npos);
  tab.frame.calls.clear();
  LinuxPageChannel::FromWebContents(&tab)->LetGo();
  assert(LastCall(tab.frame, "peekConfig") == "{}");
  for (const char* kind : {"hello", "peekHello"}) assert(asks(kind) == "{}" && tab.frame.calls.size() == 1);
  ClickRelease(tab, kLinuxLinkShift);
  SendMsg(tab, "peek", "{\"url\":\"https://example.com/late\",\"key\":\"shift\"}");
  assert(host.sent_events.empty());
  host.AttachPageChannel(&tab);
  assert(asks("peekHello").find("\"modifier\":\"shift\"") != std::string::npos);
  LinuxPageChannel::FromWebContents(&tab)->Detach();
  assert(asks("peekHello").empty());
  LinuxPageChannel::Instances().clear();
}
static void TestDeterministicLifecycleSweep() {
  ResetGlobals();
  Profile profile; LinuxAppHost host; Browser browser(&profile);
  auto current = std::make_unique<content::WebContents>(&profile);
  std::unique_ptr<content::WebContents> detached_old;
  host.RegisterTab(&browser, current.get(), "sweep", true);
  bool shown = true, attached = true, has_fresh_click = false;
  int click_flags = 0; std::string peek_mode = "shift";
  uint32_t rng = 0x5eed1234u;
  auto next = [&]() { rng = rng * 1664525u + 1013904223u; return rng >> 16; };
  int key_changes = 0, peeks = 0, splits = 0;
  for (int step = 0; step < 5000; ++step) {
    const uint32_t op = next() % 8;
    if (op == 0) {
      shown = !shown; host.hosted_[&browser].shown = shown ? "sweep" : "";
    } else if (op == 1) {
      const char* modes[] = {"shift", "alt", "off"}; peek_mode = modes[next() % 3];
      ConfigureLinuxPageLinks(base::DictValue().Set("peek", peek_mode).Set("split", "altShift"));
      ++key_changes;
    } else if (op == 2) {
      const int choices[] = {kLinuxLinkShift, kLinuxLinkAlt, kLinuxLinkAlt | kLinuxLinkShift};
      click_flags = choices[next() % 3]; ClickRelease(*current, click_flags); has_fresh_click = true;
    } else if (op == 3) {
      const char* key = click_flags == kLinuxLinkShift ? "shift" : click_flags == kLinuxLinkAlt ? "alt" : "altShift";
      const size_t before_e = host.sent_events.size(), before_c = current->frame.calls.size();
      SendMsg(*current, "peek", std::string("{\"url\":\"https://example.com/step\",\"key\":\"") + key + "\"}");
      const bool should_peek = attached && shown && has_fresh_click &&
                               ((peek_mode == "shift" && click_flags == kLinuxLinkShift) ||
                                (peek_mode == "alt" && click_flags == kLinuxLinkAlt));
      const bool should_split = attached && shown && has_fresh_click && click_flags == (kLinuxLinkAlt | kLinuxLinkShift);
      if (!attached) {
        assert(host.sent_events.size() == before_e && current->frame.calls.size() == before_c);
      } else if (should_peek || should_split) {
        assert(host.sent_events.size() == before_e + 1 && host.sent_events.back().key == "sweep");
        assert(*host.sent_events.back().data.FindString("disposition") == (should_peek ? "peek" : "split"));
        ++(should_peek ? peeks : splits);
        has_fresh_click = false;
      } else if (has_fresh_click && click_flags == kLinuxLinkShift) {
        assert(host.sent_events.size() == before_e + 1 && *host.sent_events.back().data.FindString("disposition") == "window");
        has_fresh_click = false;
      } else if (has_fresh_click && click_flags == kLinuxLinkAlt) {
        assert(host.sent_events.size() == before_e && current->frame.calls.size() == before_c + 1);
        assert(current->frame.calls.back().first == "peekRefused");
        has_fresh_click = false;
      } else {
        assert(host.sent_events.size() == before_e);
        if (has_fresh_click && click_flags == (kLinuxLinkAlt | kLinuxLinkShift)) has_fresh_click = false;
      }
    } else if (op == 4) {
      if (detached_old) { content::WebContents* p = detached_old.get(); detached_old.reset(); LinuxPageChannel::Instances().erase(p); AppTabObserver::All().erase(p); }
      detached_old = std::move(current);
      current = std::make_unique<content::WebContents>(&profile);
      browser.strip.tabs[0] = current.get();
      host.ReplaceTabContents(&browser, detached_old.get(), current.get());
      attached = true; has_fresh_click = false;
      assert(!LinuxPageChannel::FromWebContents(detached_old.get())->has_hooks() && LinuxPageChannel::FromWebContents(current.get())->has_hooks());
    } else if (op == 5 && detached_old) {
      const size_t before_e = host.sent_events.size(), before_c = detached_old->frame.calls.size();
      SendMsg(*detached_old, "peek", "{\"url\":\"https://example.com/old\",\"key\":\"shift\"}");
      assert(host.sent_events.size() == before_e && detached_old->frame.calls.size() == before_c);
    } else if (op == 6) {
      host.DetachPageChannel(current.get()); attached = false; has_fresh_click = false;
    } else if (op == 7 && !attached) {
      host.AttachPageChannel(current.get()); attached = true;
    }
  }
  assert(key_changes > 0 && peeks > 0 && splits > 0);
  LinuxPageChannel::Instances().clear();
  AppTabObserver::All().clear();
}
static base::DictValue OtherSitePages(std::initializer_list<const char*> keys) {
  base::ListValue pages;
  for (const char* key : keys) pages.Append(base::Value(key));
  base::DictValue config;
  config.Set("otherSitePages", std::move(pages));
  return config;
}
static bool ToldOtherSites(const content::WebContents& tab) {
  return LastCall(tab.frame, "peekConfig").find("\"otherSites\":true") != std::string::npos;
}
static void SiteClick(content::WebContents& tab, const std::string& url) {
  ClickRelease(tab, 0);
  SendMsg(tab, "peek", "{\"url\":\"" + url + "\",\"key\":\"site\"}");
}
static void TestLinksToOtherSitesPeekOnlyFromTheListedPages() {
  ResetGlobals();
  Profile profile; LinuxAppHost host; Browser b1(&profile), b2(&profile);
  content::WebContents pinned(&profile), plain(&profile);
  host.RegisterTab(&b1, &pinned, "pinned", true);
  host.RegisterTab(&b2, &plain, "plain", true);
  assert(!ToldOtherSites(pinned) && !ToldOtherSites(plain));
  plain.frame.calls.clear();
  host.ConfigurePageLinks(OtherSitePages({"pinned", "not made yet"}));
  assert(ToldOtherSites(pinned) && plain.frame.calls.empty());
  SiteClick(pinned, "https://elsewhere.test/a");
  assert(host.sent_events.size() == 1 && host.sent_events[0].key == "pinned" && host.sent_events[0].name == "openWindow");
  assert(*host.sent_events[0].data.FindString("disposition") == "peek" && host.sent_events[0].data.FindBool("site") == true);
  SiteClick(plain, "https://elsewhere.test/b");
  assert(host.sent_events.size() == 1 && LastCall(plain.frame, "peekRefused").find("\"follow\":true") != std::string::npos);
  host.ConfigurePageLinks(base::DictValue().Set("peek", "alt"));
  assert(ToldOtherSites(pinned) && LastCall(pinned.frame, "peekConfig").find("\"modifier\":\"alt\"") != std::string::npos);
  content::WebContents late(&profile);
  host.RegisterTab(&b2, &late, "not made yet", false);
  assert(ToldOtherSites(late));
  content::WebContents replaced(&profile);
  b1.strip.tabs[0] = &replaced;
  host.ReplaceTabContents(&b1, &pinned, &replaced);
  assert(ToldOtherSites(replaced));
  host.ConfigurePageLinks(OtherSitePages({}));
  assert(!ToldOtherSites(replaced) && !ToldOtherSites(late));
  SiteClick(replaced, "https://elsewhere.test/c");
  assert(host.sent_events.size() == 1);
  LinuxPageChannel::Instances().clear();
}
static ardia::desktop::DesktopOpenedTab Opened(const std::string& url, const std::string& opener) {
  ardia::desktop::DesktopOpenedTab opened;
  opened.foreground = true;
  opened.opener_key = opener;
  opened.payload.Set("url", url);
  opened.payload.Set("profile", "");
  opened.payload.Set("fromClick", false);
  return opened;
}
static std::string Told(LinuxAppHost& host) {
  if (host.offers.empty()) return "nothing";
  assert(host.offers.size() == 1);
  const base::DictValue offer = std::move(host.offers.back());
  host.offers.clear();
  if (!offer.FindBool("fromClick").value_or(false)) {
    assert(!offer.FindBool("mouseClick"));
    return "no click";
  }
  return *offer.FindString("url") + (*offer.FindBool("mouseClick") ? " by mouse" : " by keys");
}
static void TestAnOpenedTabSaysWhichClickOpenedIt() {
  ResetGlobals();
  Profile profile; LinuxAppHost host; Browser b1(&profile), b2(&profile);
  content::WebContents page(&profile), other(&profile), opened(&profile);
  host.RegisterTab(&b1, &page, "page", true);
  host.RegisterTab(&b2, &other, "other", true);
  host.core_.offered = &opened;
  const std::string link = "https://a.test/next";
  auto note = [&] { SendMsg(page, "newTabLink", "{\"url\":\"" + link + "\",\"mouse\":true}"); };
  auto told = [&](ardia::desktop::DesktopOpenedTab tab) {
    host.OfferTab(std::move(tab), &opened);
    host.runner.RunAll();
    return Told(host);
  };
  ClickRelease(page, 0); note();
  host.OfferTab(Opened(link, "page"), &opened);
  assert(host.runner.waiting.empty() && Told(host) == link + " by mouse");
  assert(told(Opened(link, "page")) == "no click");
  ClickRelease(page, 0); note();
  assert(told(Opened("", "page")) == link + " by mouse");
  ClickRelease(page, 0); note();
  assert(told(Opened("https://a.test/script", "page")) == "no click");
  assert(told(Opened(link, "other")) == "no click" && told(Opened(link, "")) == "no click");
  ClickRelease(page, 0); note();
  auto behind = Opened(link, "page"); behind.foreground = false;
  auto popup = Opened(link, "page"); popup.popup = true;
  auto foreign = Opened(link, "page"); foreign.foreign = true;
  auto placed = Opened(link, "page"); placed.payload.Set("targetWindow", "7");
  for (auto* tab : {&behind, &popup, &foreign, &placed}) assert(told(std::move(*tab)) == "no click");
  assert(told(Opened(link, "page")) == link + " by mouse");
  ClickRelease(page, kLinuxLinkControl); note();
  assert(told(Opened(link, "page")) == link + " by keys");
  ClickRelease(page, 0); Gate().NotePress(LinuxPageChannel::FromWebContents(&page)->surface()); note();
  assert(told(Opened(link, "page")) == link + " by keys");
  ClickRelease(other, 0); note();
  assert(told(Opened(link, "page")) == link + " by keys");
  ClickRelease(page, 0); Gate().NoteKey(0x09); Gate().NoteKey(0x0D); note();
  assert(told(Opened(link, "page")) == link + " by keys");
  ClickRelease(page, 0); g_now += 2.1; note();
  assert(told(Opened(link, "page")) == link + " by keys");
  ClickRelease(page, 0); note(); g_now += 2.1;
  assert(told(Opened(link, "page")) == "no click");
  auto script_opens = [&](const std::string& url) { SendMsg(page, "newTabLink", "{\"url\":\"" + url + "\"}"); };
  ClickRelease(page, 0); script_opens("https://a.test/one"); script_opens("https://a.test/two");
  assert(told(Opened("https://a.test/one", "page")) == "https://a.test/one by mouse");
  assert(told(Opened("https://a.test/two", "page")) == "https://a.test/two by keys");
  LinuxPageChannel::Instances().clear();
}
static void TestAnOpenedTabWaitsBrieflyForThePagesNote() {
  ResetGlobals();
  Profile profile; LinuxAppHost host; Browser b1(&profile);
  content::WebContents page(&profile);
  auto opened = std::make_unique<content::WebContents>(&profile);
  host.RegisterTab(&b1, &page, "page", true);
  host.core_.offered = opened.get();
  const std::string link = "https://a.test/late";
  auto open = [&] { ClickRelease(page, 0); LinuxPageChannel::FromWebContents(&page)->NoteActivatingInput(); host.OfferTab(Opened(link, "page"), opened.get()); };
  auto note = [&] { SendMsg(page, "newTabLink", "{\"url\":\"" + link + "\"}"); };
  open();
  assert(Told(host) == "nothing" && host.runner.waiting.size() == 1);
  note();
  Gate().NoteKey(0x0D);
  ClickRelease(page, kLinuxLinkShift);
  assert(host.runner.RunAll() == 1 && Told(host) == link + " by mouse");
  open();
  assert(host.runner.RunAll() == kLinuxLinkTabTries && Told(host) == "no click");
  const std::string next = "https://a.test/next-click";
  open();
  ClickRelease(page, 0); SendMsg(page, "newTabLink", "{\"url\":\"" + next + "\"}");
  host.OfferTab(Opened(next, "page"), opened.get());
  assert(Told(host) == next + " by mouse");
  note();
  host.runner.RunAll();
  assert(Told(host) == link + " by mouse");
  open(); note(); host.core_.offered = nullptr;
  host.runner.RunAll();
  assert(Told(host) == "nothing" && host.core_.expired == 0);
  g_now += 5; host.core_.offered = opened.get();
  open(); ardia::desktop::DesktopPrivateSessions::Get()->closed = true;
  host.runner.RunAll();
  ardia::desktop::DesktopPrivateSessions::Get()->closed = false;
  assert(Told(host) == "nothing" && host.core_.expired == 1);
  open(); host.core_.tabs.erase("page");
  host.runner.RunAll();
  assert(Told(host) == "no click");
  host.core_.tabs["page"] = &page;
  open(); opened.reset();
  host.runner.RunAll();
  assert(Told(host) == "nothing");
  opened = std::make_unique<content::WebContents>(&profile);
  host.core_.offered = opened.get();
  open(); host.InvalidateWeakPtrsForTest();
  host.runner.RunAll();
  assert(Told(host) == "nothing");
  LinuxPageChannel::Instances().clear();
}
int main() {
  TestShiftClicksFromOnePage();
  TestLinksToOtherSitesPeekOnlyFromTheListedPages();
  TestAnOpenedTabSaysWhichClickOpenedIt();
  TestAnOpenedTabWaitsBrieflyForThePagesNote();
  TestAttachConfigAndOptionalHooks();
  TestReplaceTabContentsAcrossHookSwap();
  TestRemoveMoveDetachReattachAndTeardown();
  TestAPageInAnAppWindowHasNoPeekKeysEvenBackFromTheCache();
  TestDeterministicLifecycleSweep();
  return 0;
}
'''


if __name__ == '__main__':
    unittest.main()
