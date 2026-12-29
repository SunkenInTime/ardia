import contextlib
import ctypes
import io
import os
import pathlib
import subprocess
import sys
import types
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import real_input

PLATFORMS = ('macos', 'windows', 'linux')
WINDOW = (100, 50, 1100, 750)


class FakeScreen:
    def __init__(self, rects=(WINDOW,), front=7, comes_forward=True, pointer_moves=True, taken_after=None, fails_before=None, fails_after=None):
        self.rects, self.front, self.comes_forward, self.pointer_moves = list(rects), front, comes_forward, pointer_moves
        self.at, self.posted, self.activated = (0, 0), [], []
        self.taken_after, self.fails_before, self.fails_after = taken_after, fails_before, fails_after
        self.delivered, self.pressed_elsewhere = [], []

    def windows(self, pid):
        rect = self.rects.pop(0) if len(self.rects) > 1 else self.rects[0]
        return [('small', (0, 0, 90, 90)), *([('main', rect)] if rect else [])]

    def front_pid(self):
        return self.front

    def bring_to_front(self, pid, window):
        self.activated.append(window)
        if self.comes_forward:
            self.front = pid

    def scale(self, window):
        return 1

    def pointer(self):
        return self.at

    def post(self, event):
        self.posted.append(event)
        if len(self.posted) == self.fails_before:
            raise real_input.Miss('the system refused')
        self.delivered.append(event)
        if len(self.posted) == self.fails_after:
            raise real_input.Miss('the system failed late')
        if event.get('down') and self.front != 7:
            self.pressed_elsewhere.append(event)
        if len(self.posted) == self.taken_after:
            self.front = 3
        if event['do'] == 'move' and self.pointer_moves:
            self.at = event['x'], event['y']


class Clock:
    def __init__(self):
        self.now = 0

    def __call__(self):
        return self.now

    def sleep(self, seconds):
        self.now += seconds


def hand(screen, **options):
    clock = Clock()
    return real_input.Hand(screen, 'linux', 7, clock=clock, sleep=clock.sleep, **options), clock


class KeysTest(unittest.TestCase):
    def codes(self, chord, platform):
        return [(event['code'], event['down']) for event in real_input.key_events(chord, platform)]

    def test_presses_in_order_and_releases_in_reverse(self):
        self.assertEqual(self.codes('ctrl+shift+9', 'linux'), [(37, True), (50, True), (18, True), (18, False), (50, False), (37, False)])
        self.assertEqual(self.codes('ctrl+shift+9', 'windows'), [(29, True), (42, True), (10, True), (10, False), (42, False), (29, False)])
        self.assertEqual(self.codes('ctrl+shift+9', 'macos'), [(59, True), (56, True), (25, True), (25, False), (56, False), (59, False)])

    def test_mod_is_the_main_modifier_of_each_system(self):
        self.assertEqual(self.codes('mod+l', 'macos'), self.codes('cmd+l', 'macos'))
        for platform in ('windows', 'linux'):
            self.assertEqual(self.codes('mod+l', platform), self.codes('ctrl+l', platform))

    def test_a_modifier_is_held_until_its_own_release(self):
        self.assertEqual([event['held'] for event in real_input.key_events('cmd+shift+y', 'macos')],
                         [['cmd'], ['cmd', 'shift'], ['cmd', 'shift'], ['cmd', 'shift'], ['cmd'], []])

    def test_windows_marks_the_keys_that_share_a_code_with_the_number_pad(self):
        self.assertEqual([(event['code'], event['extended']) for event in real_input.key_events('delete', 'windows')], [(0x53, True)] * 2)
        self.assertFalse(real_input.key_events('period', 'windows')[0]['extended'])

    def test_every_key_has_its_own_code_on_every_system(self):
        self.assertEqual(real_input.MAC.keys(), real_input.EVDEV.keys())
        for platform in PLATFORMS:
            codes = [tuple(real_input.key_code(name, platform).values()) for name in real_input.EVDEV]
            self.assertEqual(len(set(codes)), len(codes), platform)

    def test_refuses_anything_else(self):
        for chord in ('', 'ctrl+', 'l+ctrl', 'ctrl+ctrl', 'a+b', 'ctrl+é', 'mod+ctrl+l'):
            with self.subTest(chord=chord), self.assertRaises(ValueError):
                real_input.key_names(chord, 'linux')


class PointsTest(unittest.TestCase):
    def test_counts_from_either_edge_and_scales(self):
        self.assertEqual(real_input.place((40, 60), WINDOW, 1), (140, 110))
        self.assertEqual(real_input.place((-120, -90), WINDOW, 1), (980, 660))
        self.assertEqual(real_input.place((40, -90), WINDOW, 1.5), (160, 615))

    def test_never_leaves_the_window(self):
        for point in ((1000, 10), (10, 700), (-1001, 10)):
            with self.subTest(point=point), self.assertRaises(real_input.Miss):
                real_input.place(point, WINDOW, 1)


    def test_a_negative_number_keeps_its_edge_when_it_scales_to_nothing(self):
        self.assertEqual(real_input.place((-1, -1), WINDOW, 0.5), (1099, 749))
        self.assertEqual(real_input.place((1, 1), WINDOW, 0.4), (100, 50))


class StepsTest(unittest.TestCase):
    def test_reads_pairs(self):
        self.assertEqual(real_input.parse_steps(['click', '-1,2', 'key', 'mod+l', 'wait', '0.5'], 'macos'),
                         [('click', '-1,2'), ('key', 'mod+l'), ('wait', '0.5')])

    def test_refuses_anything_else(self):
        for words in ([], ['click'], ['click', '1'], ['click', '1,b'], ['tap', '1,2'], ['wait', '-1'], ['wait', 'nan'], ['key', 'nope']):
            with self.subTest(words=words), self.assertRaises(ValueError):
                real_input.parse_steps(words, 'linux')


class HandTest(unittest.TestCase):
    def test_clicks_after_the_pointer_arrives(self):
        screen = FakeScreen()
        hand(screen)[0].do(('right-click', '40,60'))
        self.assertEqual([(event['do'], event.get('button'), event.get('down')) for event in screen.posted],
                         [('move', None, None), ('button', 'right', True), ('button', 'right', False)])
        self.assertEqual(screen.at, (140, 110))

    def test_does_not_press_when_the_pointer_stays_away(self):
        screen = FakeScreen(pointer_moves=False)
        with self.assertRaisesRegex(real_input.Miss, 'pointer never got to 140,110'):
            hand(screen)[0].do(('click', '40,60'))
        self.assertEqual([event['do'] for event in screen.posted], ['move'])

    def test_waits_for_a_window_that_holds_still(self):
        moving = (0, 0, 1000, 700)
        screen = FakeScreen(rects=[None, moving, WINDOW, WINDOW])
        self.assertEqual(hand(screen)[0].still_window(), ('main', WINDOW))

    def test_gives_up_without_a_window(self):
        worker, clock = hand(FakeScreen(rects=[None]), wait=5)
        with self.assertRaisesRegex(real_input.Miss, 'no window that holds still'):
            worker.take_front()
        self.assertGreaterEqual(clock.now, 5)

    def test_brings_the_app_to_the_front_once(self):
        screen = FakeScreen(front=3)
        hand(screen)[0].take_front()
        self.assertEqual(screen.activated, ['main'])
        with self.assertRaisesRegex(real_input.Miss, "doesn't come to the front"):
            hand(FakeScreen(front=3, comes_forward=False))[0].take_front()

    def test_sends_nothing_to_another_app(self):
        for step in (('click', '40,60'), ('key', 'mod+l')):
            screen = FakeScreen(front=3)
            with self.subTest(step=step), self.assertRaisesRegex(real_input.Miss, 'process 3 is in front, not 7'):
                hand(screen)[0].do(step)
            self.assertEqual(screen.posted, [])


    def down(self, screen):
        held = []
        for event in screen.delivered:
            if event['do'] != 'move':
                name = event['do'], event.get('code'), event.get('button')
                held.append(name) if event['down'] else name in held and held.remove(name)
        return held

    def test_no_press_reaches_another_app_and_nothing_stays_held(self):
        for step in (('click', '40,60'), ('right-click', '40,60'), ('key', 'escape'), ('key', 'ctrl+shift+9')):
            quiet = FakeScreen()
            hand(quiet)[0].do(step)
            for at in range(1, len(quiet.posted) + 1):
                for trouble in ('taken_after', 'fails_before', 'fails_after'):
                    screen = FakeScreen(**{trouble: at})
                    with self.subTest(step=step, at=at, trouble=trouble):
                        still_to_press = any(event.get('down') for event in quiet.posted[at:])
                        with self.assertRaises(real_input.Miss) if trouble != 'taken_after' or still_to_press else contextlib.nullcontext():
                            hand(screen)[0].do(step)
                        self.assertEqual(screen.pressed_elsewhere, [])
                        self.assertEqual(self.down(screen), [])


class AdaptersTest(unittest.TestCase):
    def windows(self):
        user = mock.MagicMock()
        user.SendInput.return_value = 1
        with mock.patch.object(ctypes, 'WinDLL', return_value=user, create=True):
            return real_input.WindowsScreen(), user

    def test_windows_sends_scan_codes_and_buttons(self):
        screen, user = self.windows()
        self.assertEqual(user.SetThreadDpiAwarenessContext.call_args.args[0].value, ctypes.c_void_p(-4).value)
        for event in (*real_input.key_events('delete', 'windows'), *real_input.key_events('9', 'windows')):
            screen.post(event)
        sent = [call.args[1]._obj for call in user.SendInput.call_args_list]
        self.assertEqual([(made.type, made.either.key.vk, made.either.key.scan, made.either.key.flags) for made in sent],
                         [(1, 0, 0x53, 9), (1, 0, 0x53, 11), (1, 0, 10, 8), (1, 0, 10, 10)])
        user.SendInput.reset_mock()
        for event in (*real_input.step_events(('click', '1,1'), 'windows', WINDOW, 1), *real_input.step_events(('right-click', '1,1'), 'windows', WINDOW, 1)):
            screen.post(event)
        self.assertEqual([(made.type, made.either.mouse.flags) for made in (call.args[1]._obj for call in user.SendInput.call_args_list)], [(0, 2), (0, 4), (0, 8), (0, 16)])
        user.SetCursorPos.assert_called_with(101, 51)

    def test_windows_moves_nothing_before_it_asks_for_the_front(self):
        screen, user = self.windows()
        screen.bring_to_front(7, 42)
        self.assertEqual([call[0] for call in user.method_calls[-2:]], ['SendInput', 'SetForegroundWindow'])
        mouse = user.SendInput.call_args.args[1]._obj.either.mouse
        self.assertEqual((mouse.dx, mouse.dy, mouse.flags), (0, 0, 0))

    def test_the_mac_posts_codes_with_the_held_modifiers(self):
        quartz = mock.MagicMock(kCGEventFlagMaskNumericPad=0x200000, kCGEventFlagMaskSecondaryFn=0x800000)
        quartz.CGEventGetFlags.return_value = 0x800100
        with mock.patch.dict(sys.modules, {'Quartz': quartz, 'AppKit': types.ModuleType('AppKit')}):
            screen = real_input.MacScreen()
        for event in real_input.key_events('cmd+shift+delete', 'macos'):
            screen.post(event)
        self.assertEqual([call.args[1:] for call in quartz.CGEventCreateKeyboardEvent.call_args_list],
                         [(55, True), (56, True), (117, True), (117, False), (56, False), (55, False)])
        self.assertEqual([call.args[1] for call in quartz.CGEventSetFlags.call_args_list],
                         [0x900000, 0x920000, 0x920000, 0x920000, 0x900000, 0x800000])
        for event in real_input.step_events(('right-click', '1,1'), 'macos', WINDOW, 1):
            screen.post(event)
        self.assertEqual([call.args[1:] for call in quartz.CGEventCreateMouseEvent.call_args_list], [
            (quartz.kCGEventMouseMoved, (101, 51), quartz.kCGMouseButtonLeft),
            (quartz.kCGEventRightMouseDown, (101, 51), quartz.kCGMouseButtonRight),
            (quartz.kCGEventRightMouseUp, (101, 51), quartz.kCGMouseButtonRight)])

    def test_linux_builds_its_commands_and_waits_on_an_empty_desktop(self):
        answers = {
            'getmouselocation': 'x:1 y:2 screen:0 window:5', 'getmouselocation --shell': 'X=101\nY=51\nSCREEN=0\nWINDOW=5',
            'search --onlyvisible --pid 7': '42', 'getwindowgeometry --shell 42': 'WINDOW=42\nX=100\nY=50\nWIDTH=1000\nHEIGHT=700\nSCREEN=0',
        }
        asked = []

        def run(words, **_):
            asked.append(' '.join(words[1:]))
            return subprocess.CompletedProcess(words, 0, answers.get(asked[-1], '') + '\n', '')

        with mock.patch.object(subprocess, 'run', run), mock.patch.dict(os.environ, {'DISPLAY': ':9'}):
            screen = real_input.X11Screen()
            self.assertIsNone(screen.front_pid())
            self.assertEqual((screen.windows(7), screen.pointer()), ([('42', WINDOW)], (101, 51)))
            screen.bring_to_front(7, '42')
            self.assertEqual(asked[-1], 'windowactivate 42')
            answers.clear()
            with self.assertRaisesRegex(real_input.Miss, 'no X display'):
                real_input.X11Screen()
        xtst = mock.MagicMock()
        with mock.patch.object(screen.x11, 'send', lambda display, fake: fake(mock.MagicMock(), xtst, 'open')):
            for event in (*real_input.step_events(('right-click', '1,1'), 'linux', WINDOW, 1), *real_input.key_events('9', 'linux')):
                screen.post(event)
        self.assertEqual(xtst.XTestFakeMotionEvent.call_args.args[2:4], (101, 51))
        self.assertEqual([call.args[1:3] for call in xtst.XTestFakeButtonEvent.call_args_list], [(3, True), (3, False)])
        self.assertEqual([call.args[1:3] for call in xtst.XTestFakeKeyEvent.call_args_list], [(18, True), (18, False)])


class MainTest(unittest.TestCase):
    def main(self, *argv, ci):
        screen, said = FakeScreen(front=3), io.StringIO()
        with mock.patch.dict(os.environ, {'GITHUB_ACTIONS': ci}), mock.patch.dict(real_input.PLATFORMS, {sys.platform: ('linux', lambda: screen)}), \
                mock.patch.object(real_input, 'EVENT_GAP_SECONDS', 0), mock.patch.object(real_input, 'POLL_SECONDS', 0), contextlib.redirect_stderr(said):
            try:
                code = real_input.main(list(argv))
            except SystemExit as stopped:
                code = stopped.code
        return code, screen, said.getvalue()

    def test_sends_every_step_to_the_app(self):
        code, screen, _ = self.main('--pid', '7', 'click', '-120,-90', 'wait', '0', 'key', 'mod+l', ci='true')
        self.assertEqual((code, screen.activated, screen.at), (0, ['main'], (980, 660)))
        self.assertEqual([event['do'] for event in screen.posted], ['move', 'button', 'button', 'key', 'key', 'key', 'key'])

    def test_refuses_a_persons_machine(self):
        code, screen, said = self.main('--pid', '7', 'key', 'mod+l', ci='')
        self.assertEqual((code, screen.posted, screen.activated), (1, [], []))
        self.assertIn('runs only on a CI runner', said)

    def test_checks_every_step_before_the_first(self):
        code, screen, said = self.main('--pid', '7', 'key', 'mod+l', 'key', 'nope', ci='true')
        self.assertEqual((code, screen.posted), (2, []))
        self.assertIn("no key called 'nope'", said)

    def test_refuses_a_wait_or_scale_that_never_ends(self):
        for option in (('--wait', 'nan'), ('--wait', 'inf'), ('--wait', '-1'), ('--scale', 'nan'), ('--scale', '0')):
            code, screen, _ = self.main('--pid', '7', *option, 'key', 'y', ci='true')
            with self.subTest(option=option):
                self.assertEqual((code, screen.posted), (2, []))


if __name__ == '__main__':
    unittest.main()
