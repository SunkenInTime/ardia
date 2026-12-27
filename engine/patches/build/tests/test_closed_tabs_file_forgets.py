from pathlib import Path
import configparser
import hashlib
import os
import re
import shutil
import subprocess
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[4]
NAME = 'chromium-closed-tabs-file-forgets.patch'
PATCH = REPO / 'engine/patches' / NAME
SERIES = REPO / 'engine/patches/series'
WINDOWS_ACCEPTED = REPO / 'scripts/windows/engine/accepted-patches.txt'
PINS = REPO / 'engine/patches/build/helium-pins.ini'
COPIED_FROM = '320e043c27115e490236803d38a3bac84239eff5'
FIXTURE = Path(__file__).resolve().parent / 'fixtures/closed-tabs-file'
CORE = 'components/sessions/core'
BACKEND = {
    f'{CORE}/command_storage_backend.h': 'bca7490aa84240df3b81842a1d543f64ff1261fc46c258393b4f32d6d399a7cd',
    f'{CORE}/command_storage_backend.cc': '8c3ebfb986a762c3652f15ffc6c69d788aa9402eeed442dc0b3c17fa16b46381',
}
COMPILER = shutil.which('clang++') or shutil.which('g++')
STOPPED = 9
ALL, KEPT = 'plum,fig,pear', 'fig,pear'


def patch_for(path):
    text = PATCH.read_text()
    start = text.index(f'--- a/{path}\n')
    end = text.find('\n--- a/', start)
    return text[start:] if end < 0 else text[start:end + 1]


def added(path):
    return '\n'.join(line[1:] for line in patch_for(path).splitlines() if line.startswith('+') and not line.startswith('+++'))


def build(folder, patched=True, change=lambda text: text, driver='closed_tabs_driver.cc'):
    root = folder / 'source'
    shutil.copytree(FIXTURE / 'components', root / 'components')
    if patched:
        subprocess.run(['patch', '-p1', '--fuzz=0', '-s'], cwd=root, check=True, text=True,
                       input=''.join(patch_for(path) for path in BACKEND))
    source = ''.join(re.sub(r'^#include .*\n', '', (root / path).read_text(), flags=re.M) for path in BACKEND)
    (folder / 'command_storage_backend_under_test.cc').write_text(change(source))
    for name in ('closed_tabs_stand_ins.h', driver):
        shutil.copy(FIXTURE / name, folder)
    subprocess.run([COMPILER, '-std=c++20', '-O1', '-w', *([] if patched else ['-DUNPATCHED']),
                    '-o', str(folder / 'driver'), str(folder / driver)], check=True)
    return folder / 'driver'


class Registered(unittest.TestCase):
    def test_every_desktop_platform_gets_the_patch(self):
        self.assertIn(f'chromium {NAME}', SERIES.read_text().splitlines())
        self.assertIn(NAME, WINDOWS_ACCEPTED.read_text().splitlines())

    def test_the_copied_files_are_the_pinned_chromium_ones(self):
        pins = configparser.ConfigParser()
        pins.read(PINS)
        self.assertEqual(pins['chromium']['commit'], COPIED_FROM,
                         f'Chromium moved: copy its {", ".join(BACKEND)} into {FIXTURE.name}, update COPIED_FROM and the '
                         'hashes, and check that second_to_last_path_with_valid_marker_ still names the only older file')
        for path, digest in BACKEND.items():
            with self.subTest(path):
                self.assertEqual(hashlib.sha256((FIXTURE / path).read_bytes()).hexdigest(), digest)

    def test_a_removal_saves_only_after_the_entries_are_gone(self):
        restore = patch_for(f'{CORE}/tab_restore_service_impl.cc')
        hunk = restore[restore.index('OnNavigationEntriesDeleted() {'):]
        self.assertRegex(hunk, r'   ScheduleFullRewrite\(\);\n\+  command_storage_manager_->SaveAndDeleteOlderFile\(\);\n }')
        self.assertEqual(PATCH.read_text().count('command_storage_manager_->SaveAndDeleteOlderFile()'), 1)

    def test_both_copies_are_told_before_the_save(self):
        code = added(f'{CORE}/command_storage_manager.cc')
        body = code[code.index('::SaveAndDeleteOlderFile() {'):code.index('::DeleteOlderEncryptedFileOnceSaved() {')]
        self.assertLess(body.index('DeleteOlderFileOnceSaved'), body.index('  Save();'))
        self.assertLess(body.index('DeleteOlderEncryptedFileOnceSaved();'), body.index('  Save();'))


@unittest.skipUnless(COMPILER or os.environ.get('CI'), 'needs a C++ compiler')
class ClosedTabsFile(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not COMPILER:
            raise AssertionError('CI has no C++ compiler, so nothing here would be tested')
        cls.scratch = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.scratch.cleanup)
        cls.driver = build(Path(cls.scratch.name) / 'patched')

    def profile(self):
        return Path(tempfile.mkdtemp(dir=self.scratch.name))

    def session(self, root, kind, *steps, driver=None):
        ran = subprocess.run([str(driver or self.driver), str(root), kind, *steps], capture_output=True, text=True, timeout=30)
        self.assertIn(ran.returncode, (0, STOPPED), ran.stderr)
        return ran.returncode, ran.stdout.split()

    def read(self, root, kind):
        return self.session(root, kind, 'read')[1][-1]

    def files_with(self, root, name):
        plain = name.encode()
        dark = bytes(byte ^ 0x55 for byte in plain)
        return [file.name for file in root.rglob('Tabs_*') if plain in file.read_bytes() or dark in file.read_bytes()]

    def stopping_points(self, driver=None):
        for kind in ('plain', 'encrypted'):
            for saves in (0, 1, 2):
                for how in ('killed', 'power'):
                    for step in range(60):
                        root = self.profile()
                        self.session(root, kind, f'rewrite:{ALL}', driver=driver)
                        code, _ = self.session(root, kind, 'read', *[f'rewrite:{ALL}'] * saves, how, f'stop:{step}', f'remove:{KEPT}', driver=driver)
                        yield f'{kind}, {saves} saves, {how} at step {step}', root, kind, code
                        if code == 0:
                            break
                    else:
                        self.fail('the removal never ends')

    def test_no_stopping_point_loses_a_kept_tab_and_a_finished_removal_leaves_nothing(self):
        stopped = 0
        for where, root, kind, code in self.stopping_points():
            with self.subTest(where):
                if code == 0:
                    self.assertEqual(self.files_with(root, 'plum'), [])
                    self.assertEqual(self.read(root, kind), KEPT)
                else:
                    stopped += 1
                    self.assertIn(self.read(root, kind), (ALL, KEPT))
        self.assertGreater(stopped, 60)

    def test_without_the_patch_the_removed_page_stays_in_the_older_file(self):
        driver = build(Path(self.scratch.name) / 'plain', patched=False)
        left = [where for where, root, _, code in self.stopping_points(driver) if code == 0 and self.files_with(root, 'plum')]
        self.assertEqual([where.split(' at ')[0] for where in left],
                         [f'{kind}, {saves} saves, killed' for kind in ('plain', 'encrypted') for saves in (1, 2)])

    def test_deleting_before_the_flush_would_lose_kept_tabs_in_a_power_cut(self):
        driver = build(Path(self.scratch.name) / 'unflushed', change=lambda text: text.replace('if (!open_file_->file->Flush()) {', 'if (false) {'))
        lost = [where for where, root, kind, _ in self.stopping_points(driver) if self.read(root, kind) not in (ALL, KEPT)]
        self.assertTrue(lost)
        self.assertTrue(all('power' in where for where in lost), lost)

    def test_a_failing_disk_keeps_the_older_file_and_the_next_save_finishes(self):
        for kind in ('plain', 'encrypted'):
            for fault in ('create', 'write', 'flush', 'delete'):
                with self.subTest(kind=kind, fault=fault):
                    before = ['read', f'rewrite:{ALL}', f'fail:{fault}', f'remove:{KEPT}']
                    root = self.profile()
                    self.session(root, kind, f'rewrite:{ALL}')
                    self.session(root, kind, *before)
                    self.assertTrue(self.files_with(root, 'plum'))
                    self.assertIn(self.read(root, kind), (ALL, KEPT))
                    root = self.profile()
                    self.session(root, kind, f'rewrite:{ALL}')
                    self.session(root, kind, *before, f'rewrite:{KEPT}')
                    self.assertEqual(self.files_with(root, 'plum'), [])
                    self.assertEqual(self.read(root, kind), KEPT)

    def in_use(self):
        for kind in ('plain', 'encrypted'):
            for saves in (0, 1, 2):
                root = self.profile()
                self.session(root, kind, f'rewrite:{ALL}')
                yield f'{kind}, {saves} saves', root, kind, ['read', *[f'rewrite:{ALL}'] * saves, 'hold:delete', f'remove:{KEPT}']

    def test_a_file_in_use_goes_with_the_next_save_once_it_is_free(self):
        for where, root, kind, removal in self.in_use():
            with self.subTest(where):
                held = shutil.copytree(root, self.profile() / 'held')
                self.session(held, kind, *removal)
                self.assertTrue(self.files_with(held, 'plum'))
                self.assertEqual(self.read(held, kind), KEPT)
                self.session(root, kind, *removal, 'free:delete', f'rewrite:{KEPT}')
                self.assertEqual(self.files_with(root, 'plum'), [])
                self.assertEqual(self.read(root, kind), KEPT)

    def test_a_file_in_use_is_remembered_through_any_number_of_saves(self):
        for where, root, kind, removal in self.in_use():
            with self.subTest(where):
                self.session(root, kind, *removal, *[f'rewrite:{KEPT}'] * 3, f'remove:{KEPT}', 'free:delete', f'rewrite:{KEPT}')
                self.assertEqual(self.files_with(root, 'plum'), [])
                self.assertLessEqual(len(list(root.rglob('Tabs_*'))), 2)
                self.assertEqual(self.read(root, kind), KEPT)

    def test_a_file_in_use_goes_without_another_save(self):
        for where, root, kind, removal in self.in_use():
            with self.subTest(where):
                _, said = self.session(root, kind, *removal, 'wait', 'free:delete', 'wait')
                self.assertEqual(said[-4:], ['after', '10', 'after', '20'])
                self.assertEqual(self.files_with(root, 'plum'), [])
                self.assertEqual(self.read(root, kind), KEPT)

    def test_a_failed_flush_is_tried_again_without_another_save(self):
        for where, root, kind, removal in self.in_use():
            with self.subTest(where):
                self.session(root, kind, *[step.replace('delete', 'flush') for step in removal], 'free:flush', 'wait')
                self.assertEqual(self.files_with(root, 'plum'), [])
                self.assertEqual(self.read(root, kind), KEPT)

    def test_a_file_that_never_gets_free_is_not_tried_forever(self):
        for where, root, kind, removal in self.in_use():
            with self.subTest(where):
                _, said = self.session(root, kind, *removal, *['wait'] * 9)
                self.assertEqual(said[-10:], ['after', '10', 'after', '20', 'after', '40', 'after', '80', 'after', '160'])
                self.assertEqual(self.read(root, kind), KEPT)

    def test_a_second_file_gets_all_its_tries_while_the_first_is_still_in_use(self):
        for where, root, kind, removal in self.in_use():
            with self.subTest(where):
                _, said = self.session(root, kind, *removal, *['wait'] * 6, 'remove:pear', 'wait', 'free:delete', 'wait')
                self.assertEqual(said[-4:], ['after', '10', 'after', '20'])
                self.assertEqual([self.files_with(root, name) for name in ('plum', 'fig')], [[], []])
                self.assertEqual(self.read(root, kind), 'pear')

    def test_every_order_of_removals_saves_waits_and_failures_forgets_what_was_removed(self):
        folder = Path(self.scratch.name) / 'orders'
        walker = build(folder, driver='closed_tabs_orders.cc')
        ran = subprocess.run([str(walker), str(self.profile()), '6'], capture_output=True, text=True, timeout=300)
        self.assertEqual(ran.returncode, 0, ran.stdout + ran.stderr)
        self.assertRegex(ran.stdout, r'^ok \d{5,}')

    def test_clearing_everything_leaves_no_address(self):
        root = self.profile()
        self.session(root, 'plain', f'rewrite:{ALL}')
        self.session(root, 'plain', 'read', f'rewrite:{ALL}', 'remove:')
        self.assertEqual([self.files_with(root, name) for name in ALL.split(',')], [[], [], []])

    def test_the_file_of_open_tabs_can_never_be_marked(self):
        root = self.profile()
        self.session(root, 'open-tabs', f'rewrite:{ALL}')
        ran = subprocess.run([str(self.driver), str(root), 'open-tabs', f'rewrite:{ALL}', f'remove:{KEPT}'], capture_output=True, timeout=30)
        self.assertLess(ran.returncode, 0)
        self.assertEqual(self.read(root, 'open-tabs'), ALL)

    def test_ordinary_rewriting_keeps_its_older_file(self):
        for steps in ([f'rewrite:{ALL}', f'rewrite:{KEPT}'], [f'rewrite:{ALL}', f'remove:{KEPT}', 'rewrite:fig', 'rewrite:pear']):
            root = self.profile()
            self.session(root, 'plain', *steps)
            self.assertEqual(len(list(root.rglob('Tabs_*'))), 2)


if __name__ == '__main__':
    unittest.main()
