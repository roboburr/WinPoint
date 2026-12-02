#!/usr/bin/env python3
"""Pure synthetic strace checks: no GUI, subprocesses, sockets or live IPC.

Run: python3 -B tests/gnome/test_launch_fixture_exec.py
"""
import importlib.util
import json
from pathlib import Path
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location('launch_fixture_harness', HERE / 'harness.py')
H = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = H
SPEC.loader.exec_module(H)


def command(pid, argv, raw=None, env=31):
    return f'{pid} execve({json.dumps(raw or argv[0])}, {json.dumps(argv)}, 0x7ffe0000 /* {env} vars */) = 0'


def fixture(name):
    return ['/usr/bin/python3', '-I', '-B', str(HERE / 'scenarios/launch-focus-helper.py'),
            '--root', str(H.RUN / 'tmp/launch-focus' / name),
            '--app-id', 'org.example.WinPointLaunchFocus' + name.capitalize(),
            '--kind', 'normal' if name == 'normal' else 'application']


def ancestry():
    return [command(100, [str(H.RUN / 'prefix/bin/win11-panel'), '--http-only']),
            '100 clone(child_stack=NULL, flags=SIGCHLD) = 101',
            command(101, [str(H.RUN / 'prefix/bin/win11-launch'), '{}']),
            '101 clone(child_stack=NULL, flags=SIGCHLD) = 102']


def report(lines):
    with tempfile.TemporaryDirectory(prefix='winpoint-strace-fixture-') as temporary:
        path = Path(temporary) / 'synthetic.strace'
        path.write_text('\n'.join(lines) + '\n')
        return H.strace_exec_report([path])


class LaunchFixtureExecTests(unittest.TestCase):
    def test_exact_three_fixture_variants_are_separate_from_installers(self):
        for name in ('normal', 'warm', 'other'):
            with self.subTest(name=name):
                result = report(ancestry() + [command(102, fixture(name))])
                self.assertTrue(result['ok'], result['violations'])
                self.assertEqual(result['winpointPython']['execs'], [])
                self.assertEqual(result['winpointPython']['clicks'], 0)
                self.assertEqual(result['winpointPython']['perClick'], {})
                self.assertEqual(len(result['privateLaunchFixtureExecs']), 1)
                row = result['privateLaunchFixtureExecs'][0]
                self.assertEqual(row['fixture'], name)
                self.assertTrue(row['winpointDescendant'])

    def test_scenario_spawn_is_audited_without_becoming_an_installer(self):
        result = report([command(700, fixture('warm'))])
        self.assertTrue(result['ok'])
        self.assertFalse(result['privateLaunchFixtureExecs'][0]['winpointDescendant'])

    def test_changed_argv_or_executable_remains_forbidden_winpoint_python(self):
        valid = fixture('normal')
        changes = [valid + ['extra'], valid[:1] + ['-B', '-I'] + valid[3:],
                   valid[:2] + ['-s'] + valid[2:], valid[:3] + ['/tmp/arbitrary.py'] + valid[4:],
                   valid[:3] + [str(HERE / 'scenarios/../scenarios/launch-focus-helper.py')] + valid[4:],
                   valid[:5] + [str(H.RUN / 'tmp/launch-focus/normal/../normal')] + valid[6:],
                   valid[:5] + ['/tmp/user-directory'] + valid[6:],
                   valid[:7] + ['org.example.WinPointLaunchFocusWarm'] + valid[8:],
                   valid[:-1] + ['application'], ['python3'] + valid[1:],
                   ['/usr/bin/python3.13'] + valid[1:]]
        for argv in changes:
            with self.subTest(argv=argv):
                result = report(ancestry() + [command(102, argv)])
                self.assertFalse(result['ok'])
                self.assertEqual(result['privateLaunchFixtureExecs'], [])
                self.assertEqual(len(result['winpointPython']['execs']), 1)
        result = report(ancestry() + [command(102, valid, raw='/bin/python3')])
        self.assertFalse(result['ok'])
        self.assertEqual(result['privateLaunchFixtureExecs'], [])

    def test_truncated_argv_is_not_a_fixture(self):
        line = command(102, fixture('normal')).replace('"normal"]', '"normal"...]')
        result = report(ancestry() + [line])
        self.assertFalse(result['ok'])
        self.assertEqual(result['privateLaunchFixtureExecs'], [])

    def test_unfinished_and_execveat_keep_exact_argv_checks(self):
        line = command(102, fixture('normal'))
        pending = line.removesuffix(') = 0') + ' <unfinished ...>'
        result = report(ancestry() + [pending, '102 <... execve resumed>) = 0'])
        self.assertTrue(result['ok'], result['violations'])
        self.assertEqual(len(result['privateLaunchFixtureExecs']), 1)
        at = line.replace('execve(', 'execveat(AT_FDCWD, ', 1).replace(') = 0', ', 0) = 0')
        result = report(ancestry() + [at])
        self.assertTrue(result['ok'], result['violations'])
        self.assertEqual(len(result['privateLaunchFixtureExecs']), 1)
        failed = line.replace(') = 0', ') = -1 ENOENT (No such file or directory)')
        result = report(ancestry() + [failed])
        self.assertTrue(result['ok'])
        self.assertEqual(result['privateLaunchFixtureExecs'], [])

    def test_fixture_does_not_consume_or_bypass_installer_clicks(self):
        work = str(H.RUN / 'cache/win11-gnome/winpoint/work/0.9.0')
        head = ['/usr/bin/python3', '-E', '-s', '-B', work + '/bundle/scripts/install.py',
                work + '/bundle', '--lang', 'en', '--no-session']
        check = head + ['--check']
        install = head + ['--status', work + '/install.status', '--log', work + '/install.log']
        mark = command(900, ['/usr/bin/true', H.WINPOINT_CLICK + '-1'])
        before = ancestry() + [command(102, fixture('normal')), command(102, check, env=12)]
        self.assertFalse(report(before)['ok'])
        good = ancestry() + [mark, command(102, check, env=12), command(102, fixture('normal')),
                            command(102, install, env=12)]
        result = report(good)
        self.assertTrue(result['ok'], result['violations'])
        self.assertEqual(result['winpointPython']['perClick'], {'1': ['check', 'install']})
        self.assertEqual(len(result['privateLaunchFixtureExecs']), 1)
        for extra in (command(102, check, env=12), command(102, install, env=12),
                      command(102, ['/usr/bin/python3', '-c', 'print(1)'])):
            self.assertFalse(report(good + [extra])['ok'])
        self.assertFalse(report(ancestry() + [mark, command(102, install, env=12)])['ok'])
        self.assertFalse(report(ancestry() + [mark, command(102, check, env=40)])['ok'])
        self.assertFalse(H.winpoint_expected_problems({'1': ['check', 'install']}, {'1': ['check', 'install']}))
        self.assertTrue(H.winpoint_expected_problems({}, {'1': ['check', 'install']}))

    def test_all_real_privilege_and_updater_tools_remain_forbidden(self):
        for name in H.FORBIDDEN_EXEC:
            with self.subTest(name=name):
                result = report(ancestry() + [command(102, fixture('normal')),
                                            command(103, ['/usr/bin/' + name])])
                self.assertFalse(result['ok'])
                self.assertIn('executed /usr/bin/' + name, result['violations'])
                stub = report([command(103, [str(H.RUN / 'stubs' / name)])])
                self.assertTrue(stub['ok'], stub['violations'])


if __name__ == '__main__':
    unittest.main()
