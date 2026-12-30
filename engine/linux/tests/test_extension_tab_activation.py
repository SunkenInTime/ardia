import re
import unittest

from support import REPO, LINUX

DESKTOP = REPO / 'engine/desktop/src/ardia/desktop'
WIN = REPO / 'engine/windows/src/ardia/win'


def body(text, start, end):
    begin = text.index(start)
    return text[begin:text.index(end, begin + len(start))]


class ExtensionTabActivationTests(unittest.TestCase):
    hosts = {'linux': (LINUX / 'ac_linux_app_host.cc').read_text(), 'windows': (WIN / 'host.cc').read_text()}
    shared = (DESKTOP / 'ac_desktop_extension_windows.cc').read_text()
    patch = (REPO / 'engine/patches/chromium-extension-tab-activation.patch').read_text()

    def test_each_host_takes_the_hook_reports_every_shown_tab_and_answers_the_rest_when_it_stops(self):
        for name, host in self.hosts.items():
            with self.subTest(host=name):
                for call in ('TakeActivations();', 'TabPlaced(key);', 'StopActivations();'):
                    self.assertEqual(host.count(f'extension_windows_.{call}'), 1)
                self.assertNotIn('g_ardia_show_tab_for_extension', host)
                show = host[re.search(r'base::DictValue (?:Host::)?ShowTab\(', host).start():]
                show = show[:re.search(r'base::DictValue (?:Host::)?CloseTab\(', show).start()]
                self.assert_placement(name, show)

    def assert_placement(self, name, show):
        placed = show.index('extension_windows_.TabPlaced(key);')
        self.assertLess(show.index('hosted.shown = key;'), placed)
        after = show[placed:]
        if name == 'windows':
            after = re.sub(r'''if \(!shaped\) \{\s*return Error\("the page window couldn't take its shape"\);\s*\}''',
                           '', after, count=1)
        self.assertNotIn('Error', after)

    def test_no_other_error_can_follow_placement(self):
        placed = 'hosted.shown = key;\nextension_windows_.TabPlaced(key);\n'
        retry = '''if (!shaped) {
    return Error("the page window couldn't take its shape");
  }'''
        for name, tail in (('linux', retry), ('windows', retry + retry),
                           ('windows', retry.replace('!shaped', '!shown')),
                           ('windows', retry.replace("couldn't take its shape", 'failed')),
                           ('windows', retry + '\nreturn Error("unexpected");')):
            with self.subTest(host=name, tail=tail), self.assertRaises(AssertionError):
                self.assert_placement(name, placed + tail)

    def test_a_tab_off_screen_asks_the_app_and_waits_a_second_at_most(self):
        activate = body(self.shared, 'bool DesktopExtensionWindows::Activate(', 'void DesktopExtensionWindows::ExpireActivation(')
        self.assertIn('delegate_->KeyShownIn(browser)', activate)
        self.assertLess(activate.index('if (!asked) {\n    return false;'), activate.index('delegate_->EmitToApp('))
        self.assertRegex(activate, r'"event", "activation"\)\s*\.Set\("key", key\)\s*\.Set\("reason", "extension"\)')
        self.assertRegex(activate, r'ExpireActivation,\s*weak_factory_\.GetWeakPtr\(\), \*asked\),\s*base::Seconds\(1\)\);')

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
