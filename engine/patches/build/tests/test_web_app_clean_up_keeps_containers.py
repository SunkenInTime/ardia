from pathlib import Path
import os
import re
import shutil
import subprocess
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[4]
NAME = 'chromium-web-app-clean-up-keeps-containers.patch'
PATCH = REPO / 'engine/patches' / NAME
SERIES = REPO / 'engine/patches/series'
WINDOWS_ACCEPTED = REPO / 'scripts/windows/engine/accepted-patches.txt'
CONTAINERS = REPO / 'engine/chromium/src/chrome/browser/ardia'
FIXTURE = Path(__file__).resolve().parent / 'fixtures/storage-clean-up'
SOURCE = 'content/browser/storage_partition_impl_map.cc'
HEADER = 'content/public/browser/ardia_container_note.h'
COMPILER = shutil.which('clang++') or shutil.which('g++')
GIVEN_DRIVER = os.environ.get('ARDIA_STORAGE_DRIVER')
NOTE, MARK = 'ardia-deleted', 'ardia-used-again'
KILLED = 9


def container(byte):
    return 'ardia-container-' + byte * 16


def patch_for(path):
    text = PATCH.read_text()
    start = text.index(f'+++ b/{path}\n')
    start = text.rindex('--- ', 0, start)
    end = text.find('\n--- ', start)
    return text[start:] if end < 0 else text[start:end + 1]


def patched(folder):
    target = Path(folder) / SOURCE
    target.parent.mkdir(parents=True)
    shutil.copy(FIXTURE / SOURCE, target)
    subprocess.run(['patch', '-p1', '--fuzz=0', '-s'], cwd=folder, check=True, text=True,
                   input=patch_for(SOURCE) + patch_for(HEADER))
    return target.read_text(), (Path(folder) / HEADER).read_text()


def without_includes(source):
    return re.sub(r'^#include .*\n', '', source, flags=re.M)


def build(folder, source, header, change=lambda text: text):
    folder.mkdir(parents=True, exist_ok=True)
    (folder / 'storage_partition_under_test.cc').write_text(without_includes(header) + change(without_includes(source)))
    for name in ('storage_stand_ins.h', 'clean_up_driver.cc'):
        shutil.copy(FIXTURE / name, folder)
    subprocess.run([COMPILER, '-std=c++20', '-Wno-return-type-c-linkage', '-o', str(folder / 'driver'), str(folder / 'clean_up_driver.cc')],
                   check=True)
    return folder / 'driver'


class NamesAndPlatforms(unittest.TestCase):
    def test_every_desktop_platform_gets_the_patch(self):
        self.assertIn(f'chromium {NAME}', SERIES.read_text().splitlines())
        self.assertIn(NAME, WINDOWS_ACCEPTED.read_text().splitlines())

    def test_the_kept_name_is_the_one_containers_use(self):
        prefix = re.search(r'kContainerPartitionPrefix =\s*"([^"]+)"', (CONTAINERS / 'ac_container_partitions.h').read_text())
        code = (CONTAINERS / 'ac_container_partitions.cc').read_text()
        hash_bytes = int(re.search(r'kPartitionHashBytes = (\d+);', code).group(1))
        self.assertIn('base::HexEncode(base::span(digest).first<kPartitionHashBytes>())', code)
        patch = PATCH.read_text()
        self.assertIn(f'kPrefix = "{prefix.group(1)}"', patch)
        self.assertIn(f'kPrefix.size() + {hash_bytes * 2} ', patch)


@unittest.skipUnless(COMPILER or GIVEN_DRIVER, 'needs a C++ compiler or ARDIA_STORAGE_DRIVER')
class DeletedContainers(unittest.TestCase):
    X, Y = container('0A'), container('1B')
    LOOKALIKES = ('ardia-container-', 'ardia-container-notes', 'ardia-container-' + '0A' * 15,
                  'ardia-container-' + '0A' * 17, 'ardia-container-' + '0G' * 16, 'my-ardia-container-' + '0A' * 16)
    change = staticmethod(lambda text: text)

    @classmethod
    def setUpClass(cls):
        cls.scratch = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.scratch.cleanup)
        folder = Path(cls.scratch.name)
        cls.driver = Path(GIVEN_DRIVER) if GIVEN_DRIVER else build(folder / 'build', *patched(folder / 'patched'), cls.change)

    def setUp(self):
        self.root = Path(tempfile.mkdtemp(dir=self.scratch.name)).resolve()

    def session(self, *commands, status=0):
        ran = subprocess.run([str(self.driver), str(self.root), *commands], capture_output=True, text=True, timeout=20)
        if status is not None:
            self.assertEqual(ran.returncode, status, f'{commands}\n{ran.stdout}{ran.stderr}')
        self.status = ran.returncode
        return ran.stdout.split('\n')[:-1]

    def folder(self, name, profile='one'):
        return self.root / profile / 'Storage/ext' / name

    def cookies(self, name, profile='one'):
        file = self.folder(name, profile) / 'def/Cookies'
        return file.read_text() if file.exists() else None

    def deleting(self, name):
        return [f'start:{name}', f'obliterate:{name}', 'run', f'note:{name}', 'run']

    def deleted_while_loaded(self, name):
        return [f'write:{name}', 'run', *self.deleting(name)]

    def test_a_clean_up_takes_noted_and_unknown_folders_and_no_other_container(self):
        self.session(f'write:{self.X}', f'write:{self.Y}', 'run', *self.deleting(self.X))
        for name in ('removed-app', *self.LOOKALIKES):
            (self.folder(name) / 'def').mkdir(parents=True)
        self.assertEqual(self.session(f'noted:{self.X}', f'noted:{self.Y}'), ['noted 1', 'noted 0'])
        self.session('clean', 'run')
        self.assertEqual([path.name for path in self.folder('').iterdir()], [self.Y])
        self.assertEqual(self.cookies(self.Y), 'living')

    def test_a_clean_up_leaves_a_noted_folder_that_is_still_loaded(self):
        self.session(*self.deleted_while_loaded(self.X), 'clean', 'run')
        self.assertTrue((self.folder(self.X) / 'def').exists())
        self.session('clean', 'run')
        self.assertFalse(self.folder(self.X).exists())

    def test_an_unloaded_container_loses_its_folder_and_needs_no_note(self):
        self.session(f'write:{self.X}')
        self.session(f'start:{self.X}', f'obliterate:{self.X}', 'run', f'note:{self.X}', 'run')
        self.assertFalse(self.folder(self.X).exists())

    def test_a_container_that_comes_back_in_the_same_session_keeps_its_new_data(self):
        self.session(*self.deleted_while_loaded(self.X), f'use:{self.X}', f'write:{self.X}')
        self.session('clean', 'run')
        self.assertEqual(self.cookies(self.X), 'living')

    def test_a_container_that_comes_back_after_a_restart_keeps_its_new_data(self):
        self.session(*self.deleted_while_loaded(self.X))
        self.session(f'write:{self.X}')
        self.session('clean', 'run')
        self.assertEqual(self.cookies(self.X), 'living')

    def test_a_container_used_during_its_deletion_gets_no_note(self):
        steps = self.deleted_while_loaded(self.X)
        for at in range(steps.index(f'start:{self.X}') + 1, len(steps)):
            with self.subTest(after=steps[at - 1]):
                self.setUp()
                self.session(*steps[:at], f'use:{self.X}', *steps[at:], f'write:{self.X}')
                self.session('clean', 'run')
                self.assertEqual(self.cookies(self.X), 'living')

    def test_a_page_that_closes_during_or_after_the_deletion_leaves_the_note(self):
        steps = self.deleted_while_loaded(self.X)
        for at in range(steps.index(f'start:{self.X}') + 1, len(steps) + 1):
            with self.subTest(after=steps[at - 1]):
                self.setUp()
                self.session(*steps[:at], f'get:{self.X}', *steps[at:])
                self.assertEqual(self.session(f'noted:{self.X}'), ['noted 1'])

    def test_a_crash_at_any_step_never_costs_living_data(self):
        life = [*self.deleted_while_loaded(self.X), f'use:{self.X}', f'write:{self.X}', 'run',
                *self.deleting(self.X), f'use:{self.X}', f'write:{self.X}', 'run']
        saved = 0
        for step in range(200):
            self.setUp()
            self.session(f'die-at:{step}', *life, status=None)
            self.assertIn(self.status, (0, KILLED))
            finished = self.status == 0
            before = self.cookies(self.X)
            for clean_step in range(12):
                self.session(f'die-at:{clean_step}', 'clean', 'run', status=None)
                self.assertIn(self.status, (0, KILLED))
            self.session('clean', 'run')
            if before == 'living':
                saved += 1
                self.assertEqual(self.cookies(self.X), 'living', f'killed at step {step}')
            if finished:
                break
        self.assertTrue(finished)
        self.assertGreaterEqual(saved, 3)

    def test_a_deleted_container_that_was_killed_before_its_note_stays(self):
        self.session(f'write:{self.X}', 'run', f'start:{self.X}', f'obliterate:{self.X}', 'run')
        self.session('clean', 'run')
        self.assertTrue(self.folder(self.X).exists())

    def test_a_note_that_cannot_be_written_leaves_the_folder(self):
        self.session(f'refuse:{NOTE}', *self.deleted_while_loaded(self.X))
        self.assertFalse((self.folder(self.X) / NOTE).exists())
        self.session('clean', 'run')
        self.assertTrue(self.folder(self.X).exists())

    def test_a_note_that_cannot_be_removed_is_marked_and_never_trusted_again(self):
        self.session(*self.deleted_while_loaded(self.X))
        self.assertEqual(self.session(f'keep:{NOTE}', f'use:{self.X}', f'write:{self.X}'), ['use 1'])
        self.assertTrue((self.folder(self.X) / NOTE).exists())
        self.assertTrue((self.folder(self.X) / MARK).exists())
        self.session('clean', 'run')
        self.assertEqual(self.cookies(self.X), 'living')

    def test_a_container_whose_note_stays_valid_is_refused_and_its_folder_is_not_used(self):
        self.session('write:', *self.deleted_while_loaded(self.X), *self.deleted_while_loaded(self.Y))
        before = sorted(path.relative_to(self.root) for path in self.folder(self.X).rglob('*'))
        regular = (self.root / 'one/Cookies').read_text()
        out = self.session(f'keep:{NOTE}', f'refuse:{MARK}', f'use:{self.X}', f'get:{self.X}', f'write:{self.X}', f'get:{self.X}', f'write:{self.Y}', 'run')
        path = f'one/Storage/ext/{self.X}-unsaved/def'
        self.assertEqual([line for line in out if not line.startswith('log')], ['use 0', f'get {path}', f'get {path}'])
        logged = [line for line in out if line.startswith('log')]
        self.assertEqual(len(logged), 1)
        self.assertNotIn(self.X, logged[0])
        self.assertEqual(sorted(path.relative_to(self.root) for path in self.folder(self.X).rglob('*')), before)
        self.assertEqual((self.root / 'one/Cookies').read_text(), regular)
        self.session('clean', 'run')
        self.assertFalse(self.folder(self.X).exists())
        self.assertFalse(self.folder(self.X + '-unsaved').exists())

    def test_a_second_deletion_starts_only_once_the_old_note_is_gone(self):
        self.session(*self.deleted_while_loaded(self.X))
        self.session(f'keep:{NOTE}', f'write:{self.X}')
        self.assertEqual(self.session(f'keep:{NOTE}', f'start:{self.X}', f'note:{self.X}', 'run', f'noted:{self.X}'), ['start data', 'noted 0'])
        self.assertEqual(self.cookies(self.X), 'living')
        self.assertEqual(self.session(f'get:{self.X}', *self.deleting(self.X), f'noted:{self.X}')[1:], ['start folder', 'noted 1'])
        self.assertFalse((self.folder(self.X) / MARK).exists())

    def test_a_container_that_comes_back_once_the_disk_works_again_keeps_its_data(self):
        for loaded in (False, True):
            with self.subTest(loaded=loaded):
                self.setUp()
                self.session(*self.deleted_while_loaded(self.X))
                first = self.deleted_while_loaded(self.X) if loaded else []
                self.assertEqual(self.session(*first, f'keep:{NOTE}', f'refuse:{MARK}', f'start:{self.X}', f'use:{self.X}', 'repair',
                                              f'use:{self.X}', f'write:{self.X}', 'run')[-3:], ['start data', 'use 0', 'use 1'])
                self.assertFalse(self.folder(self.X + '-unsaved').exists())
                self.session('clean', 'run')
                self.assertEqual(self.cookies(self.X), 'living')

    def test_links_are_never_followed(self):
        self.session(f'write:{self.Y}', *self.deleted_while_loaded(self.X))
        note = (self.folder(self.X) / NOTE).read_text()
        self.folder(self.Y).rename(self.root / 'elsewhere')
        (self.root / 'elsewhere' / NOTE).write_text(note.replace(self.X, self.Y))
        self.folder(self.Y).symlink_to(self.root / 'elsewhere')
        self.assertEqual(self.session(f'noted:{self.Y}', f'start:{self.Y}', f'note:{self.Y}', 'run', 'clean', 'run'), ['noted 0', 'start loaded-data'])
        self.assertTrue(self.folder(self.Y).is_symlink())
        self.assertEqual((self.root / 'elsewhere/def/Cookies').read_text(), 'living')
        self.session(*self.deleted_while_loaded(self.X))
        (self.folder(self.X) / NOTE).rename(self.root / 'note')
        (self.folder(self.X) / NOTE).symlink_to(self.root / 'note')
        self.assertEqual(self.session(f'noted:{self.X}', 'clean', 'run', f'use:{self.X}'), ['noted 0', 'use 1'])
        self.assertEqual((self.root / 'note').read_text(), note)
        self.assertTrue(self.folder(self.X).exists())

    def test_a_note_counts_only_whole_and_in_its_own_folder(self):
        self.session(f'write:{self.Y}', *self.deleted_while_loaded(self.X))
        note = (self.folder(self.X) / NOTE).read_text()
        for text in ('', note[:len(note) // 2], note, note.replace(self.X, self.Y) + 'x'):
            (self.folder(self.Y) / NOTE).write_text(text)
            self.assertEqual(self.session(f'noted:{self.Y}'), ['noted 0'], text)

    def test_a_clean_up_that_waits_while_a_container_comes_back_leaves_it(self):
        self.session(*self.deleted_while_loaded(self.X))
        self.session('clean', f'use:{self.X}', f'write:{self.X}', 'run')
        self.assertEqual(self.cookies(self.X), 'living')

    def test_the_lock_is_held_once_from_every_look_at_a_note_to_what_follows(self):
        self.session(*self.deleted_while_loaded(self.X), *self.deleted_while_loaded(self.Y))
        self.assertEqual(self.session(f'noted:{self.X}', f'noted:{self.Y}', f'use:{self.Y}', f'use:{self.Y}', 'clean', 'run',
                                      f'get:{self.X}', *self.deleting(self.X), f'noted:{self.X}')[:4], ['noted 1', 'noted 1', 'use 1', 'use 1'])
        self.session('clean', 'run')
        self.assertFalse(self.folder(self.X).exists())
        self.assertTrue(self.folder(self.Y).exists())

    def test_two_profiles_never_share_a_note(self):
        self.session(f'write:{self.X}', 'profile:two', *self.deleted_while_loaded(self.X), 'profile:one', f'use:{self.X}')
        self.session('clean', 'run', 'profile:two', 'clean', 'run')
        self.assertEqual(self.cookies(self.X), 'living')
        self.assertFalse(self.folder(self.X, 'two').exists())

    def test_a_use_in_one_profile_never_vouches_for_the_other(self):
        self.session(*self.deleted_while_loaded(self.X), 'profile:two', *self.deleted_while_loaded(self.X))
        self.session(f'write:{self.X}', 'profile:two', f'write:{self.X}')
        self.session('clean', 'run', 'profile:two', 'clean', 'run')
        self.assertEqual([self.cookies(self.X), self.cookies(self.X, 'two')], ['living', 'living'])

    def test_the_disk_is_looked_at_once_per_container_until_it_is_deleted(self):
        out = self.session('get:', 'get:extension', 'looks', f'use:{self.X}', f'get:{self.X}', 'looks',
                           *[f'use:{self.X}', f'get:{self.X}'] * 50, 'looks', f'write:{self.X}', *self.deleting(self.X), 'looks',
                           *[f'get:{self.X}'] * 50, 'looks', f'use:{self.X}', 'looks', *[f'use:{self.X}'] * 50, 'looks')
        looks = [int(line.split()[1]) for line in out if line.startswith('looks')]
        self.assertEqual([looks[0], looks[2], looks[4], looks[6]], [0, 0, 0, 0])
        self.assertEqual([looks[1], looks[5]], [2, 2])


if __name__ == '__main__':
    unittest.main()
