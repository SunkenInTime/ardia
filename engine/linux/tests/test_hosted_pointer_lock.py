import re
import unittest
from support import ROOT

PATCHES = ROOT.parent / 'patches'
PATCH = PATCHES / 'chromium-linux-wayland-hosted-pointer-lock.patch'
HOSTED = PATCHES / 'chromium-linux-wayland-hosted-pages.patch'
HOST = 'ui/views/widget/desktop_aura/desktop_window_tree_host_linux.cc'
EXTENSION = 'ui/platform_window/extensions/wayland_extension.h'
WINDOW = 'ui/ozone/platform/wayland/host/wayland_window.'
TOPLEVEL = 'ui/ozone/platform/wayland/host/wayland_toplevel_window.'
CONSTRAINTS = 'ui/ozone/platform/wayland/host/wayland_zwp_pointer_constraints.'
HOSTED_WINDOW = 'ui/ozone/platform/wayland/host/wayland_hosted_window.cc'
MOUSE_LOCK_ENTRY_POINTS = ('SupportsMouseLock', 'LockMouse', 'UnlockMouse')
POINTER_LOCK_DECLARATIONS = ('  virtual bool SupportsPointerLock() = 0;', '  virtual void LockPointer(bool enabled) = 0;')

HUNK = re.compile(r'^@@ -\d+(?:,\d+)? \+\d+(?:,\d+)? @@ ?(.*)$')


class Hunk:
    def __init__(self, scope):
        self.scope = scope
        self.before = []
        self.after = []

    def text(self, side):
        return '\n'.join([self.scope, *getattr(self, side)]) + '\n'


def hunks(patch_text):
    files = {}
    current = None
    path = None
    for line in patch_text.splitlines():
        if line.startswith('--- a/'):
            path = line[len('--- a/'):]
            files.setdefault(path, [])
            current = None
            continue
        if path is None or line.startswith('+++ '):
            continue
        header = HUNK.match(line)
        if header:
            current = Hunk(header.group(1))
            files[path].append(current)
        elif current is not None:
            if line.startswith((' ', '-')) or line == '':
                current.before.append(line[1:])
            if line.startswith((' ', '+')) or line == '':
                current.after.append(line[1:])
    return files


def after(text, marker):
    return text[text.index(marker):]


class HostedPointerLockTests(unittest.TestCase):
    def setUp(self):
        self.assertTrue(PATCH.exists(), f'{PATCH.name} is missing')
        self.files = hunks(PATCH.read_text())

    def scoped(self, path, marker, side='after'):
        found = [after(hunk.text(side), marker) for hunk in self.files[path] if marker in hunk.text(side)]
        self.assertTrue(found, f'{path}: no hunk reaches {marker!r}')
        return found

    def test_the_patch_is_linux_only_and_after_the_hosted_pages_patch(self):
        steps = [line.split() for line in (PATCHES / 'series').read_text().splitlines() if line.startswith('chromium ')]
        names = [step[1] for step in steps]
        self.assertIn(PATCH.name, names)
        at = names.index(PATCH.name)
        self.assertEqual(steps[at], ['chromium', PATCH.name, 'linux'])
        self.assertGreater(at, names.index(HOSTED.name))
        self.assertEqual(names.count(PATCH.name), 1)

    def test_mouse_lock_asks_the_extension_every_wayland_window_has(self):
        for entry in MOUSE_LOCK_ENTRY_POINTS:
            with self.subTest(entry=entry):
                for code in self.scoped(HOST, f'DesktopWindowTreeHostLinux::{entry}('):
                    self.assertIn('ui::GetWaylandExtension(*platform_window())', code)
                    self.assertNotIn('GetWaylandToplevelExtension', code)

    def test_pointer_lock_is_declared_for_every_wayland_window_not_only_toplevels(self):
        every_window = 'class COMPONENT_EXPORT(PLATFORM_WINDOW) WaylandExtension {'
        toplevel_only = 'class COMPONENT_EXPORT(PLATFORM_WINDOW) WaylandToplevelExtension {'
        for declaration in POINTER_LOCK_DECLARATIONS:
            with self.subTest(declaration=declaration):
                self.assertTrue(any(declaration in code for code in self.scoped(EXTENSION, every_window)))
                self.assertTrue(any(declaration in code for code in self.scoped(EXTENSION, toplevel_only, 'before')))
                for code in self.scoped(EXTENSION, toplevel_only):
                    self.assertNotIn(declaration, code)

    def test_each_window_locks_its_root_and_host_surfaces_with_pointer_guard(self):
        header = ''.join(hunk.text('after') for hunk in self.files[WINDOW + 'h'])
        self.assertIn('  bool SupportsPointerLock() override;\n  void LockPointer(bool enabled) override;\n', header)
        source = ''.join(hunk.text('after') for hunk in self.files[WINDOW + 'cc'])
        self.assertIn('#include "ui/ozone/platform/wayland/host/wayland_hosted_window.h"\n', source)
        self.assertIn('#include "ui/ozone/platform/wayland/host/wayland_zwp_pointer_constraints.h"\n', source)
        self.assertIn('connection()->seat() && connection()->seat()->pointer()', source)
        lock = after(source, 'void WaylandWindow::LockPointer(bool enabled) {')
        lock_body = lock[:lock.index('\n}\n')]
        self.assertIn('AsWaylandHostedWindow()', lock_body)
        self.assertIn('pointer_constraints->LockPointer(root_surface(), host_surface);', lock_body)
        for suffix in ('h', 'cc'):
            with self.subTest(file=TOPLEVEL + suffix):
                toplevel = ''.join(hunk.text('after') for hunk in self.files[TOPLEVEL + suffix])
                self.assertNotIn('LockPointer', toplevel)

    def test_constraints_lock_both_surfaces_drop_the_unused_one_and_unlock_on_detach(self):
        cc = ''.join(hunk.text('after') for hunk in self.files[CONSTRAINTS + 'cc'])
        self.assertIn('UnlockPointer();', cc)
        self.assertIn('!connection_->seat() ||', cc)
        self.assertIn('!connection_->seat()->pointer()', cc)
        self.assertIn('host_locked_pointer_.reset(zwp_pointer_constraints_v1_lock_pointer(', cc)
        self.assertIn('self->host_locked_pointer_.reset();', cc)
        self.assertIn('self->locked_pointer_.reset();', cc)
        self.assertIn('void WaylandZwpPointerConstraints::UnlockOwner(WaylandSurface* owner)', cc)
        self.assertIn('g_ardia_wayland_hosted_pointer_lock(surface->surface(), true);', cc)
        self.assertIn('g_ardia_wayland_hosted_pointer_lock(reinterpret_cast<void*>(notify_page),', cc)
        self.assertLess(
            cc.index('g_ardia_wayland_hosted_pointer_lock(surface->surface(), true);'),
            cc.index('host_locked_pointer_.reset(zwp_pointer_constraints_v1_lock_pointer('),
        )
        hosted_cc = ''.join(hunk.text('after') for hunk in self.files[HOSTED_WINDOW])
        self.assertIn('void (*g_ardia_wayland_hosted_pointer_lock)(void* page_surface,', hosted_cc)
        self.assertEqual(hosted_cc.count('LockPointer(false);'), 3)

    def test_hosted_pages_keep_the_lock_they_inherit(self):
        hosted = HOSTED.read_text()
        self.assertIn('class WaylandHostedWindow final : public WaylandWindow {', hosted)
        for name in ('SupportsPointerLock', 'LockPointer', 'SupportsMouseLock'):
            with self.subTest(name=name):
                self.assertNotIn(name, hosted)

    def test_no_patch_routes_mouse_lock_through_the_toplevel_extension(self):
        for patch in sorted(PATCHES.glob('*.patch')):
            for line in patch.read_text().splitlines():
                if line.startswith('+') and not line.startswith('+++'):
                    with self.subTest(patch=patch.name):
                        self.assertFalse('GetWaylandToplevelExtension' in line and 'Lock' in line, line)


if __name__ == '__main__':
    unittest.main()
