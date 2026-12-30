import pathlib
import re
import tempfile
import unittest

from support import VALUES, compile_and_run, method, REPO, LINUX, FIXTURES


class ExtensionHelperTests(unittest.TestCase):
    def test_requests_manifests_listing_changes_prompts_and_surface_books(self):
        with tempfile.TemporaryDirectory(prefix='ardia-extensions-') as directory:
            root = pathlib.Path(directory)
            (root / 'base').mkdir()
            (root / 'base/values.h').write_text(VALUES)
            output = compile_and_run(self, 'extensions', [LINUX / 'ac_linux_extensions.cc', FIXTURES / 'extensions_scenarios.cc'],
                                     extra_includes=[root])
        self.assertIn('extensions scenarios passed', output)
        native = re.findall(r'^capability (\S+)$', output, re.M)
        self.assertEqual(len(native), 5)


class ExtensionRouteTests(unittest.TestCase):
    def test_action_bursts_keep_each_extension_and_a_fixed_deadline(self):
        layer = REPO / 'engine/chromium/src/chrome/browser/ardia'
        source = (layer / 'ac_extension_actions.cc').read_text()
        update = method(source, 'void OnExtensionActionUpdated(')
        self.assertNotIn('Changed(', update)
        self.assertIn('OnShuttingDown()', method(source, 'void Release()'))
        callbacks = [update, method(source, 'void EmitActions('), method(source, 'void OnShuttingDown(')]
        with tempfile.TemporaryDirectory(prefix='ardia-actions-') as directory:
            root = pathlib.Path(directory)
            (root / 'actions.h').write_text('\n'.join(callbacks).replace(' override', ''))
            compile_and_run(self, 'actions', [FIXTURES / 'extension_action_updates.cc'], extra_includes=[root])

    def test_all_desktops_reuse_only_unchanged_action_bitmaps(self):
        for adapter in [LINUX / 'ac_linux_extension_service.cc',
                        REPO / 'engine/core/src/ardia/core/ardiacore_tab_extensions.mm',
                        REPO / 'engine/windows/src/ardia/win/webui/webui_extensions.cc']:
            with self.subTest(adapter=adapter):
                self.assertIn('ardia::ExtensionActionIcon(context, action, tab_id)', adapter.read_text())
        layer = REPO / 'engine/chromium/src/chrome/browser/ardia'
        source = (layer / 'ac_extension_actions.cc').read_text()
        icon = method(source, 'std::string ExtensionActionIcon(')
        self.assertLess(icon.index('GetExplicitlySetIcon'), icon.index('GetDeclarativeIcon'))
        self.assertIn('GetRepresentation(2.0f)', icon)
        self.assertIn('StateFor<ActionIcons>', icon)
        with tempfile.TemporaryDirectory(prefix='ardia-icons-') as directory:
            root = pathlib.Path(directory)
            (root / 'icons.h').write_text(method(source, 'class ActionIcons :') + ';')
            compile_and_run(self, 'icons', [FIXTURES / 'extension_action_icons.cc'], extra_includes=[root])

    def test_shared_registry_watch_covers_lists_and_external_changes(self):
        layer = REPO / 'engine/chromium/src/chrome/browser/ardia'
        listing = method((layer / 'ac_extensions.cc').read_text(), 'AC_PROFILE_CALL(ac_extensions_list)')
        self.assertIn('WatchExtensionActions(call.profile())', listing)
        self.assertLess(listing.index('WatchExtensionActions'), listing.index('.List('))
        source = (layer / 'ac_extension_actions.cc').read_text()
        callbacks = ['OnExtensionInstalled', 'OnExtensionLoaded', 'OnExtensionUnloaded',
                     'OnExtensionUninstalled', 'RegistryChanged', 'EmitRegistryChange']
        with tempfile.TemporaryDirectory(prefix='ardia-registry-') as directory:
            root = pathlib.Path(directory)
            (root / 'base').mkdir()
            (root / 'base/values.h').write_text(VALUES)
            methods = [method(source, 'void ' + name + '(') for name in callbacks]
            (root / 'callbacks.h').write_text('\n'.join(methods).replace(' override', ''))
            compile_and_run(self, 'registry', [FIXTURES / 'extension_registry.cc'], extra_includes=[root])

    def test_summary_exits_before_the_detailed_generator_and_never_enumerates_hosts(self):
        layer = REPO / 'engine/chromium/src/chrome/browser/ardia'
        listing = method((layer / 'ac_extensions.cc').read_text(), 'AC_PROFILE_CALL(ac_extensions_list)')
        self.assertRegex(listing, r'if \(call.Bool\("summary"\)\) \{\s*return ardia::ListExtensionSummary')
        self.assertLess(listing.index('ListExtensionSummary'), listing.index('.List('))
        source = (layer / 'ac_extension_summary.cc').read_text()
        self.assertIn('GenerateInstalledExtensionsSet()', source)
        for forbidden in ['ExtensionInfoGenerator', 'GetDistinctHosts', 'CreateExtensionsInfo', 'permissions_data']:
            self.assertNotIn(forbidden, source)
        for field in ['id', 'name', 'enabled', 'incognito', 'pinned', 'pinnedIndex', 'hasAction',
                      'actionTitle', 'actionIcon', 'icon', 'mayModify', 'optionsUrl', 'location',
                      'sidePanel', 'version', 'path']:
            self.assertRegex(source, rf'\.Set\(\s*"{field}"')

    def test_every_forwarded_management_call_has_an_engine_route(self):
        code = r'''
#include "ardia/linux/ac_linux_contract.h"
#include <cassert>
using namespace ardiacore::linux_contract;
int main() {
  for (auto name : {"extensions.list", "extensions.install", "extensions.installCrx", "extensions.setEnabled",
                    "extensions.uninstall", "extensions.reload", "extensions.configure", "extensions.watchActions",
                    "extensions.syncState", "extensions.syncApply", "extensions.loadHealth", "search.engines"}) assert(FindRoute(name));
  for (auto name : {"extensions.actionStates", "extensions.sidePanelUrl", "extensions.inspectUnpacked",
                    "extensions.chooseFolder", "extensions.resolveInstallPrompt"}) assert(!FindRoute(name));
  assert(EventName("extensions.action") == "extensions.action" && EventName("extensions.sync") == "extensions.sync");
}
'''
        with tempfile.TemporaryDirectory(prefix='ardia-extension-routes-') as directory:
            source = pathlib.Path(directory) / 'routes.cc'
            source.write_text(code)
            compile_and_run(self, 'extension-routes', [source])


if __name__ == '__main__':
    unittest.main()
