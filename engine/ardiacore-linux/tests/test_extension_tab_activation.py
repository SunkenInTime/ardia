import unittest

from support import REPO, LINUX

WINDOWS_HOST = REPO / 'scripts/windows/engine/src/ardia/win/host.cc'


def body(text, start, end):
    begin = text.index(start)
    return text[begin:text.index(end, begin + len(start))]


class ExtensionTabActivationTests(unittest.TestCase):
    host = (LINUX / 'ac_linux_app_host.cc').read_text()
    patch = (REPO / 'engine/patches/chromium-extension-tab-activation.patch').read_text()

    def test_the_host_takes_the_hook_only_while_the_app_runs(self):
        start = body(self.host, '  bool StartLibrary(', '    if (!browser_observation_.IsObserving()) {')
        self.assertIn('return TheHost().ShowTabForExtension(contents, std::move(shown));', start)
        self.assertEqual(self.host.count('g_ardia_show_tab_for_extension = nullptr;'), 2)

    def test_a_tab_off_screen_asks_the_app_and_answers_once_shown(self):
        request = body(self.host, '  bool ShowTabForExtension(', '  void ExpireExtensionTabShow(')
        self.assertIn('extension_tab_shows_.Ask(key, found->second.parent,', request)
        self.assertIn('if (!ask) {\n      return false;', request)
        self.assertIn('if (ask->announce) {\n      Emit("bridge", base::DictValue()\n                         .Set("event", "activation")\n                         .Set("key", key)\n                         .Set("reason", "extension"));', request)
        self.assertIn('&LinuxAppHost::ExpireExtensionTabShow,\n                       weak_factory_.GetWeakPtr(), ask->id),', request)
        show = body(self.host, '  base::DictValue ShowTab(const base::DictValue& args, uint64_t parent) {', '  base::DictValue CloseTab(')
        self.assertTrue(show.rstrip().endswith('FinishExtensionTabShows(key);\n    return OkDict();\n  }'))
        stopping = body(self.host, '  void StopWatchingBrowsers() {', '  void SetEventSink(')
        self.assertIn('extension_tab_shows_.TakeAll()', stopping)

    def test_the_windows_host_does_the_same(self):
        host = WINDOWS_HOST.read_text()
        start = body(host, 'void Host::Start() {', '\n}\n')
        self.assertIn('return Host::Get()->ShowTabForExtension(contents, std::move(shown));', start)
        self.assertIn('extension_windows_.Enable();', start)
        stop = body(host, 'void Host::Stop() {', '\n}\n')
        self.assertLess(stop.index('g_ardia_show_tab_for_extension = nullptr;'), stop.index('extension_tab_shows_.TakeAll()'))
        show = body(host, 'base::DictValue Host::ShowTab(', '\n}\n')
        self.assertLess(show.index('extension_windows_.TabShown('), show.index('extension_tab_shows_.Finish(key)'))
        self.assertIn('extension_windows_.TabHidden(shown);', body(host, 'void Host::Hide(', '\n}\n'))
        self.assertIn('extension_windows_.WindowDetached(ParentId(window));', body(host, 'void Host::DetachWindow(', '\n}\n'))

    def test_the_patch_hooks_update_and_highlight_on_linux_and_windows(self):
        series = (REPO / 'engine/patches/series').read_text().splitlines()
        self.assertEqual(series[series.index('chromium chromium-extension-tab-opener.patch') + 1],
                         'chromium chromium-extension-tab-activation.patch linux,win')
        update = self.patch[self.patch.index('TabsUpdateFunction::Run()'):]
        self.assertIn('+       params->update_properties.highlighted.value_or(false))) {', update)
        self.assertIn('+          FROM_HERE, std::move(respond), base::Seconds(1));\n+      return RespondLater();', update)
        highlight = self.patch[self.patch.index('TabsHighlightFunction::Run()'):self.patch.index('TabsUpdateFunction::Run()')]
        self.assertIn('+    if (g_ardia_show_tab_for_extension(active_tab->GetContents(),', highlight)
        self.assertIn('+          FROM_HERE, std::move(respond), base::Seconds(1));\n+      return RespondLater();', highlight)


if __name__ == '__main__':
    unittest.main()
