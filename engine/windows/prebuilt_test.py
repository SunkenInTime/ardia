#!/usr/bin/env python3
"""Tests that engine/windows/prebuilt.json pins the Windows engine key of the commit its engine was built from
(engine/engine-key.sh --platform win <source>), keyed with this checkout's engine/engine-key.test-paths so a change to
the test trees the key leaves out moves the pin without a new engine, and that the patches the key hashes are the ones
series_win.py applies. The macOS and Linux tables get the same check for each four-field row added since
CARRIED_BEFORE: the commit its built key's engine-<built key:12> tag names must key to the built key, and to the row's
key with the test paths of the commit that added the row (this checkout's for a row not committed yet), so a later
test path leaves earlier rows valid. The pin's source must also be the source pinned where HEAD meets the base branch
(origin/$GITHUB_BASE_REF, origin/main by default), in each of HEAD's parents and, on a push, at the last green CI
commit (the commit the push replaced if that isn't known), or a commit after them, so a pull request that moves the
Windows pin back fails, and a push that does is reported once its run completes. A pin whose key is HEAD's own
Windows key is exempt: it is the engine of this tree's inputs, the rule commit-tables.sh pins by. Needs
the source commits, tags and the base branch's history in this checkout (CI checks out with fetch-depth: 0).

Usage: python3 engine/windows/prebuilt_test.py
"""
import gc
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
import warnings
from unittest import mock

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import series_win as build

PREBUILT = os.path.join(build.HERE, 'prebuilt.json')
ENGINE_KEY = os.path.join(build.REPO, 'engine', 'engine-key.sh')
TEST_PATHS = 'engine/engine-key.test-paths'
CARRIED_BEFORE = '24a4654cd144e6b6418e3c13db34c7108922ad33'
RETRY_AFTER = (2, 5)
PIN_PATH = 'engine/windows/prebuilt.json'
BASE = f'origin/{os.environ.get("GITHUB_BASE_REF") or "main"}'
TABLES = {
    'engine/prebuilt/macos-arm64.tsv': 'macos',
    'engine/prebuilt/macos-x64.tsv': 'macos',
    'engine/prebuilt/linux-x64.tsv': 'linux',
    'engine/prebuilt/linux-arm64.tsv': 'linux',
}


OLD_TABLES = {
    'engine/prebuilt/macos-arm64.tsv': 'packages/ardiacore/prebuilt-engines.tsv',
    'engine/prebuilt/macos-x64.tsv': 'packages/ardiacore/prebuilt-engines-mac-x64.tsv',
    'engine/prebuilt/linux-x64.tsv': 'packages/ardiacore/prebuilt-engines-linux.tsv',
    'engine/prebuilt/linux-arm64.tsv': 'packages/ardiacore/prebuilt-engines-linux-arm64.tsv',
}


def git(*args, stdin=None, env=None):
    return subprocess.run(['git', '-C', build.REPO, *args], input=stdin, capture_output=True, text=True, env=env)


def read(*args, stdin=None):
    for wait in (*RETRY_AFTER, None):
        done = git(*args, stdin=stdin)
        if done.returncode == 0:
            return done.stdout
        if wait is None:
            raise AssertionError(f'git {" ".join(args)} failed {len(RETRY_AFTER) + 1} times: {done.stderr.strip()}')
        time.sleep(wait)


def fetch_old_tables(tables, since):
    if git('config', '--get', 'remote.origin.promisor').stdout.strip() != 'true':
        return
    listed = read('rev-list', '--objects', '--missing=print', 'HEAD', since, '--', *tables).splitlines()
    missing = [line[1:].split()[0] for line in listed if line.startswith('?')]
    if missing:
        read('-c', 'fetch.negotiationAlgorithm=noop', 'fetch', '-q', '--no-tags', '--no-write-fetch-head',
             '--no-auto-maintenance', '--no-filter', '--stdin', 'origin', stdin='\n'.join(missing))


def table_at(rev, table):
    text = read('show', f'{rev}:{table}')
    if not any(line and not line.startswith('#') for line in text.splitlines()):
        raise AssertionError(f'{table} at {rev[:12]} has no rows')
    return text


def checkout_test_paths(text=None):
    if text is not None:
        return read('hash-object', '-w', '--stdin', stdin=text).strip()
    if os.path.isfile(os.path.join(build.REPO, TEST_PATHS)):
        return read('hash-object', '-w', '--', TEST_PATHS).strip()
    return None


def committed_test_paths(rev):
    return git('rev-parse', '--verify', '--quiet', f'{rev}:{TEST_PATHS}').stdout.strip() or None


def adding_commit(table, row):
    line = '\t'.join(row)
    if line not in read('show', f'HEAD:{table}').splitlines():
        return None
    return read('log', '--follow', '-n1', '--format=%H', '-S', line, 'HEAD', '--', table).strip() or None


def with_test_paths(commit, blob):
    scratch = tempfile.mkdtemp(prefix='prebuilt-key-')
    try:
        env = {**os.environ, 'GIT_INDEX_FILE': os.path.join(scratch, 'index')}
        steps = [('read-tree', commit)]
        if blob:
            steps.append(('update-index', '--add', '--cacheinfo', f'100644,{blob},{TEST_PATHS}'))
        else:
            steps.append(('update-index', '--force-remove', '--', TEST_PATHS))
        for step in steps:
            done = git(*step, env=env)
            if done.returncode != 0:
                raise AssertionError(f'git {step[0]} failed: {done.stderr.strip()}')
        done = git('write-tree', '--missing-ok', env=env)
        if done.returncode != 0:
            raise AssertionError(f'git write-tree failed: {done.stderr.strip()}')
        return done.stdout.strip()
    finally:
        shutil.rmtree(scratch, ignore_errors=True)


def engine_key(platform, tree):
    keyed = subprocess.run([ENGINE_KEY, '--platform', platform, tree], capture_output=True, text=True)
    return keyed.stdout.strip() if keyed.returncode == 0 else f'no key ({keyed.stderr.strip()})'


def carried_rows(text):
    rows = (line.split('\t') for line in text.splitlines() if line and not line.startswith('#'))
    return [tuple(fields) for fields in rows if len(fields) == 4]


def carried_row_problems(table, platform, text, before_text, current_test_paths=None):
    before = set(carried_rows(before_text))
    current = checkout_test_paths(current_test_paths)
    problems = []
    for row in carried_rows(text):
        if row in before:
            continue
        key, tag, _, built = row
        where = f'{table}: the row for {key[:12]}'
        if tag != f'engine-{built[:12]}':
            problems.append(f'{where} names {tag}, not engine-{built[:12]}, the release of its built key')
            continue
        source = git('rev-parse', '--verify', '--quiet', f'refs/tags/{tag}^{{commit}}').stdout.strip()
        if not source:
            problems.append(f'{where}: the tag {tag} is not in this checkout: fetch tags (fetch-depth: 0)')
            continue
        built_from = engine_key(platform, source)
        if built_from != built:
            problems.append(f'{where}: {tag} names {source[:12]}, whose {platform} key is {built_from[:12]}, not its built key {built[:12]}')
            continue
        added = adding_commit(table, row)
        rules = f'the {TEST_PATHS} of {added[:12]}, which added the row' if added else f'this checkout\'s {TEST_PATHS}'
        rekeyed = engine_key(platform, with_test_paths(source, committed_test_paths(added) if added else current))
        if rekeyed != key:
            problems.append(f'{where}: {source[:12]}, which {tag} was built from, keys to {rekeyed[:12]} with {rules}, '
                            'so the row would serve an engine built from other sources')
    return problems


def pushed_from():
    if os.environ.get('GITHUB_EVENT_NAME') != 'push':
        return None
    if os.environ.get('BASE_SHA'):
        return os.environ['BASE_SHA']
    with open(os.environ['GITHUB_EVENT_PATH']) as f:
        before = json.load(f).get('before') or ''
    return before if before.strip('0') else None


def rollback_problem(repo, source, base, before=None, keys_this_tree=lambda: False):
    def run(*args):
        return subprocess.run(['git', '-C', repo, *args], capture_output=True, text=True)

    if run('rev-parse', '--is-shallow-repository').stdout.strip() == 'true':
        return f'this checkout is shallow, so the pins on {base} cannot be compared: fetch its history (fetch-depth: 0)'
    tip = run('rev-parse', '--verify', '--quiet', f'{base}^{{commit}}').stdout.strip()
    if not tip:
        return f'{base}, the base branch, is not in this checkout: fetch it (fetch-depth: 0)'
    fork = run('merge-base', 'HEAD', tip).stdout.strip()
    if not fork:
        return f'HEAD shares no history with {base}: fetch its history (fetch-depth: 0)'
    for at in dict.fromkeys([fork, *run('rev-parse', 'HEAD^@').stdout.split(), *([before] if before else [])]):
        listed = run('ls-tree', '--name-only', at, '--', PIN_PATH, 'scripts/windows/engine/prebuilt.json')
        if listed.returncode != 0:
            return f'git ls-tree {at[:12]} failed: {listed.stderr.strip()}'
        if not listed.stdout.strip():
            continue
        path = listed.stdout.splitlines()[0]
        shown = run('show', f'{at}:{path}')
        if shown.returncode != 0:
            return f'{PIN_PATH} at {at[:12]} could not be read: {shown.stderr.strip()}'
        pinned = json.loads(shown.stdout).get('source')
        if not pinned:
            continue
        for commit in (pinned, source):
            if run('cat-file', '-e', f'{commit}^{{commit}}').returncode != 0:
                return f'{commit}, a pinned Windows engine source, is not in this checkout: fetch its history (fetch-depth: 0)'
        descends = run('merge-base', '--is-ancestor', pinned, source)
        if descends.returncode == 1:
            if keys_this_tree():
                continue
            return (f'{PIN_PATH}: source {source[:12]} is not {pinned[:12]}, the source pinned at {at[:12]}, or a commit '
                    'after it, and its key is not HEAD\'s Windows key, so the change would move the Windows engine pin back')
        if descends.returncode != 0:
            return f'git merge-base --is-ancestor failed: {descends.stderr.strip()}'
    return None


class CarriedRowTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if git('cat-file', '-e', f'{CARRIED_BEFORE}^{{commit}}').returncode != 0:
            raise AssertionError(f'{CARRIED_BEFORE}, before which carried rows are not re-keyed, is not in this checkout: fetch its history (fetch-depth: 0)')
        fetch_old_tables([*TABLES, *OLD_TABLES.values()], CARRIED_BEFORE)

    def before(self, table):
        return table_at(CARRIED_BEFORE, OLD_TABLES[table])

    def test_each_carried_row_since_the_rule_rekeys_its_built_engines_source_to_its_key(self):
        problems = []
        for table, platform in TABLES.items():
            with open(os.path.join(build.REPO, table)) as f:
                problems += carried_row_problems(table, platform, f.read(), self.before(table))
        self.assertEqual(problems, [])

    def test_a_carried_row_that_maps_a_key_to_an_engine_of_other_sources_is_refused(self):
        table = 'engine/prebuilt/macos-arm64.tsv'
        before = self.before(table)
        with open(os.path.join(build.REPO, table)) as f:
            text = f.read()
        rows = carried_rows(text)
        fresh = [row for row in rows if row not in set(carried_rows(before))]
        self.assertTrue(fresh, f'{table} has no carried row since {CARRIED_BEFORE[:12]} to tamper with')
        key, tag, sha, built = fresh[0]
        older = [fields for fields in (line.split('\t') for line in before.splitlines() if line and not line.startswith('#'))
                 if len(fields) == 3 and fields[0] != built and fields[1].startswith('engine-')][-1]
        stale = '\t'.join((key, older[1], older[2], older[0]))
        problems = carried_row_problems(table, 'macos', text.replace('\t'.join(fresh[0]), stale), before)
        self.assertEqual(len(problems), 1, problems)
        self.assertIn('keys to', problems[0])
        relabelled = '\t'.join((key, 'engine-000000000000', sha, built))
        problems = carried_row_problems(table, 'macos', text.replace('\t'.join(fresh[0]), relabelled), before)
        self.assertEqual(problems, [f'{table}: the row for {key[:12]} names engine-000000000000, not {tag}, the release of its built key'])

    def test_a_committed_carried_row_keeps_the_test_paths_of_the_commit_that_added_it(self):
        table = 'engine/prebuilt/macos-arm64.tsv'
        before = self.before(table)
        with open(os.path.join(build.REPO, table)) as f:
            text = f.read()
        committed = [row for row in carried_rows(text) if row not in set(carried_rows(before)) and adding_commit(table, row)]
        self.assertTrue(committed, f'{table} has no committed carried row since {CARRIED_BEFORE[:12]}')
        key, tag, _, _ = committed[0]
        with open(os.path.join(build.REPO, TEST_PATHS)) as f:
            later = f.read() + 'engine/patches/build/env.sh\n'
        source = git('rev-parse', '--verify', '--quiet', f'refs/tags/{tag}^{{commit}}').stdout.strip()
        self.assertNotEqual(engine_key('macos', with_test_paths(source, checkout_test_paths(later))), key,
                            'the later test path must move the key, or this test proves nothing')
        self.assertEqual(carried_row_problems(table, 'macos', text, before, current_test_paths=later), [])


class OldTableTest(unittest.TestCase):
    TABLE = 'table.tsv'

    def setUp(self):
        self.scratch = tempfile.mkdtemp(prefix='prebuilt-tables-')
        self.addCleanup(shutil.rmtree, self.scratch, True)
        self.origin = os.path.join(self.scratch, 'origin')
        subprocess.run(['git', 'init', '-q', '-b', 'main', self.origin], check=True)
        self.use(self.origin)
        for name in ('uploadpack.allowFilter', 'uploadpack.allowAnySHA1InWant'):
            read('config', name, 'true')
        self.versions = ['', '# no rows\n', 'first\trow\n', 'first\trow\nsecond\trow\n']
        self.commits = [self.commit(text) for text in self.versions]

    def use(self, repo):
        for patch in (mock.patch.object(build, 'REPO', repo), mock.patch.object(time, 'sleep')):
            self.sleep = patch.start()
            self.addCleanup(patch.stop)

    def commit(self, text):
        with open(os.path.join(build.REPO, self.TABLE), 'w') as f:
            f.write(text)
        read('add', self.TABLE)
        read('-c', 'user.name=t', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', 'commit', '-q', '-m', 'table')
        return read('rev-parse', 'HEAD').strip()

    def partial_clone(self):
        clone = os.path.join(self.scratch, 'clone')
        subprocess.run(['git', 'clone', '-q', '--no-checkout', '--filter=blob:none', f'file://{self.origin}', clone], check=True)
        self.use(clone)

    def object_of(self, commit):
        blob = read('rev-parse', f'{commit}:{self.TABLE}').strip()
        return os.path.join(build.REPO, '.git', 'objects', blob[:2], blob[2:])

    def test_a_table_git_cannot_read_is_reported_with_gits_error(self):
        os.remove(self.object_of(self.commits[2]))
        with self.assertRaisesRegex(AssertionError, r'git show .* failed 3 times: (fatal|error): .+'):
            table_at(self.commits[2], self.TABLE)
        with self.assertRaisesRegex(AssertionError, r'git log .* failed 3 times: (fatal|error): .+'):
            adding_commit(self.TABLE, ('first', 'row'))

    def test_a_table_without_rows_is_refused(self):
        for commit in self.commits[:2]:
            with self.assertRaisesRegex(AssertionError, 'has no rows'):
                table_at(commit, self.TABLE)

    def test_one_failed_read_is_tried_again(self):
        stored = self.object_of(self.commits[2])
        os.rename(stored, stored + '.away')
        self.sleep.side_effect = lambda _: os.rename(stored + '.away', stored)
        self.assertEqual(table_at(self.commits[2], self.TABLE), self.versions[2])
        self.sleep.assert_called_once_with(RETRY_AFTER[0])

    def test_every_old_table_is_fetched_at_once_and_a_failed_fetch_is_tried_again(self):
        self.partial_clone()
        away = self.origin + '.away'
        os.rename(self.origin, away)
        self.sleep.side_effect = lambda _: os.rename(away, self.origin)
        fetch_old_tables([self.TABLE], self.commits[2])
        self.sleep.assert_called_once_with(RETRY_AFTER[0])
        os.rename(self.origin, away)
        self.assertEqual([read('show', f'{commit}:{self.TABLE}') for commit in self.commits], self.versions)
        self.assertEqual(adding_commit(self.TABLE, ('first', 'row')), self.commits[2])
        fetch_old_tables([self.TABLE], self.commits[2])

    def test_old_tables_that_cannot_be_fetched_are_reported_with_gits_error(self):
        self.partial_clone()
        shutil.rmtree(self.origin)
        with self.assertRaisesRegex(AssertionError, r'fetch .* failed 3 times: (fatal|error): .+'):
            fetch_old_tables([self.TABLE], self.commits[2])


class PrebuiltKeyTest(unittest.TestCase):
    def setUp(self):
        self.unclosed = []
        caught = warnings.catch_warnings()
        caught.__enter__()
        self.addCleanup(caught.__exit__, None, None, None)
        warnings.simplefilter('error', ResourceWarning)
        self.addCleanup(setattr, sys, 'unraisablehook', sys.unraisablehook)
        sys.unraisablehook = lambda unraisable: self.unclosed.append(repr(unraisable.exc_value))
        with open(PREBUILT) as f:
            self.pin = json.load(f)

    def tearDown(self):
        gc.collect()
        self.assertEqual(self.unclosed, [], 'a file was left open')

    def test_the_pin_names_its_source_commit_and_key(self):
        self.assertRegex(self.pin.get('source', ''), r'^[0-9a-f]{40}$')
        self.assertRegex(self.pin.get('key', ''), r'^[0-9a-f]{40}$')

    def test_the_key_is_the_windows_key_of_the_source_commit(self):
        source = self.pin['source']
        if git('cat-file', '-e', f'{source}^{{commit}}').returncode != 0:
            self.fail(f'{source}, the prebuilt engine\'s source, is not in this checkout: fetch its history (fetch-depth: 0)')
        keyed = subprocess.run([ENGINE_KEY, '--platform', 'win', with_test_paths(source, checkout_test_paths())], capture_output=True, text=True)
        self.assertEqual(keyed.returncode, 0, keyed.stderr)
        self.assertEqual(keyed.stdout.strip(), self.pin['key'],
                         f'engine/windows/prebuilt.json: the Windows key of {source[:12]} with this checkout\'s {TEST_PATHS} '
                         f'is {keyed.stdout.strip()}, not the pinned key: pin the key engine/engine-key.sh --platform win gives '
                         'the engine\'s source commit with this checkout\'s test paths')

    def test_the_source_is_the_base_branchs_pinned_source_or_a_commit_after_it(self):
        problem = rollback_problem(build.REPO, self.pin['source'], BASE, pushed_from(),
                                   lambda: engine_key('win', 'HEAD') == self.pin['key'])
        self.assertIsNone(problem)

    def test_the_key_hashes_the_patches_the_build_applies_in_order(self):
        planned = build.plan_patches(build.checkout_text)
        self.assertEqual([(name, build.checkout_path(rel)) for name, rel in planned], build.names())
        with open(os.path.join(build.HERE, 'accepted-patches.txt')) as f:
            self.assertEqual([name for name, _ in planned], [line.strip() for line in f])
        steps = subprocess.run([sys.executable, '-I', '-c', KEY_STEPS, build.REPO], capture_output=True, text=True)
        self.assertEqual(steps.returncode, 0, steps.stderr)
        self.assertEqual(steps.stdout.split(), [rel for _, rel in planned])


class RollbackTest(unittest.TestCase):
    def setUp(self):
        self.repo = tempfile.mkdtemp(prefix='prebuilt-rollback-')
        self.addCleanup(shutil.rmtree, self.repo, True)
        self.git('init', '-q', '--bare')
        self.root = self.commit('root')
        self.older = self.commit('older', self.root)
        self.pinned = self.commit('pinned', self.older, pin=self.older)
        self.later = self.commit('later', self.pinned, pin=self.older)
        self.side = self.commit('side', self.root)
        self.branch('main', self.later)
        self.branch('work', self.later)
        self.git('symbolic-ref', 'HEAD', 'refs/heads/work')

    def git(self, *args, stdin=None):
        done = subprocess.run(['git', '-C', self.repo, '-c', 'user.name=t', '-c', 'user.email=t@t', *args],
                              input=stdin, capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stderr)
        return done.stdout.strip()

    def commit(self, message, parent=None, pin=None):
        tree = self.git('mktree', stdin='')
        if pin:
            blob = self.git('hash-object', '-w', '--stdin', stdin=json.dumps({'source': pin}))
            engine = self.git('mktree', stdin=f'100644 blob {blob}\tprebuilt.json\n')
            windows = self.git('mktree', stdin=f'040000 tree {engine}\twindows\n')
            tree = self.git('mktree', stdin=f'040000 tree {windows}\tengine\n')
        return self.git('commit-tree', tree, '-m', message, *(['-p', parent] if parent else []))

    def branch(self, name, commit):
        self.git('update-ref', f'refs/heads/{name}', commit)

    def test_a_source_after_the_base_branchs_pin_or_equal_to_it_passes(self):
        self.assertIsNone(rollback_problem(self.repo, self.later, 'main'))
        self.assertIsNone(rollback_problem(self.repo, self.older, 'main'))

    def test_a_source_before_the_base_branchs_pin_is_refused(self):
        problem = rollback_problem(self.repo, self.root, 'main')
        self.assertIn(f'source {self.root[:12]} is not {self.older[:12]}', problem)
        self.assertIn('move the Windows engine pin back', problem)

    def test_a_source_on_a_branch_apart_from_the_base_branchs_pin_is_refused(self):
        self.assertIn('move the Windows engine pin back', rollback_problem(self.repo, self.side, 'main'))

    def test_a_base_branch_without_a_pin_passes(self):
        self.branch('unpinned', self.root)
        self.branch('work', self.side)
        self.assertIsNone(rollback_problem(self.repo, self.side, 'unpinned'))

    def test_a_branch_behind_the_base_branch_is_held_to_the_pin_where_it_forked(self):
        repinned = self.commit('repinned', self.later, pin=self.later)
        self.branch('main', repinned)
        self.branch('work', self.pinned)
        self.assertIsNone(rollback_problem(self.repo, self.older, 'main'))
        self.branch('work', self.commit('merged', repinned))
        self.assertIn('move the Windows engine pin back', rollback_problem(self.repo, self.older, 'main'))

    def test_a_push_that_moves_the_base_branchs_pin_back_is_refused(self):
        rolled = self.commit('rolled back', self.later, pin=self.root)
        self.branch('main', rolled)
        self.branch('work', rolled)
        problem = rollback_problem(self.repo, self.root, 'main')
        self.assertIn(f'the source pinned at {self.later[:12]}', problem)

    def test_a_push_of_several_commits_is_held_to_the_pin_it_replaced(self):
        repinned = self.commit('repinned', self.later, pin=self.later)
        rolled = self.commit('rolled back', repinned, pin=self.older)
        pushed = self.commit('pushed', rolled, pin=self.older)
        self.branch('main', pushed)
        self.branch('work', pushed)
        problem = rollback_problem(self.repo, self.older, 'main', before=repinned)
        self.assertIn(f'the source pinned at {repinned[:12]}', problem)

    def test_a_push_is_compared_with_the_last_green_commit_or_else_the_commit_it_replaced(self):
        event = os.path.join(self.repo, 'event.json')
        for name, green, before, expected in (
            ('push', self.root, self.later, self.root),
            ('push', '', self.later, self.later),
            ('push', '', '0' * 40, None),
            ('pull_request', '', self.later, None),
        ):
            with self.subTest(name=name, green=green, before=before):
                with open(event, 'w') as f:
                    json.dump({'before': before}, f)
                with mock.patch.dict(os.environ, GITHUB_EVENT_NAME=name, GITHUB_EVENT_PATH=event, BASE_SHA=green):
                    self.assertEqual(pushed_from(), expected)

    def test_an_older_source_whose_key_is_this_trees_windows_key_passes(self):
        self.assertIsNone(rollback_problem(self.repo, self.root, 'main', keys_this_tree=lambda: True))

    def test_the_key_exemption_still_reports_a_later_pin_whose_source_is_missing(self):
        gone = self.commit('gone', self.root, pin='0' * 40)
        problem = rollback_problem(self.repo, self.root, 'main', before=gone, keys_this_tree=lambda: True)
        self.assertIn('is not in this checkout', problem)

    def test_a_base_branch_pin_that_cannot_be_read_is_reported(self):
        blob = self.git('rev-parse', f'{self.later}:{PIN_PATH}')
        os.remove(os.path.join(self.repo, 'objects', blob[:2], blob[2:]))
        self.assertIn('could not be read', rollback_problem(self.repo, self.root, 'main'))

    def test_a_missing_base_branch_or_source_is_reported(self):
        self.assertIn('is not in this checkout', rollback_problem(self.repo, self.later, 'origin/nowhere'))
        self.assertIn('is not in this checkout', rollback_problem(self.repo, '0' * 40, 'main'))

    def test_a_shallow_checkout_is_told_to_fetch_the_history(self):
        shallow = os.path.join(self.repo, 'shallow')
        self.git('clone', '-q', '--depth=1', '--no-local', '--branch', 'work', f'file://{self.repo}', shallow)
        problem = rollback_problem(shallow, self.later, 'origin/main')
        self.assertIn('shallow', problem)
        self.assertIn('fetch-depth: 0', problem)


KEY_STEPS = '''
import importlib.util, pathlib, sys
sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location('engine_key', pathlib.Path(sys.argv[1], 'engine', 'engine-key.py'))
key = importlib.util.module_from_spec(spec)
spec.loader.exec_module(key)
print('\\n'.join(path for _, path in key.WinPlan(key.WorkTree()).steps))
'''


if __name__ == '__main__':
    unittest.main()
