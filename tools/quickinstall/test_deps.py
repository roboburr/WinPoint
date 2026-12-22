"""Offline POSIX/PTY tests. All package, OS and permission checks use private executable doubles."""
import os
from pathlib import Path
import pty
import runpy
import shlex
import shutil
import socket
import subprocess as sp
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
SCRIPT = (HERE / 'install.sh').read_text()
MARKER = '# Pass the script as an argument'
SHELLS = [['/bin/sh'], ['/usr/bin/bash']]
if shutil.which('busybox'):
    SHELLS.append([shutil.which('busybox'), 'sh'])


def terminal(args, env, answer='yes', tty=True):
    master, slave = pty.openpty()
    try:
        if tty:
            os.write(master, (answer + '\n').encode())
        return sp.run(args, stdin=slave if tty else sp.DEVNULL, env=env,
                      text=True, capture_output=True, timeout=9)
    finally:
        os.close(slave)
        os.close(master)


class Entry(unittest.TestCase):
    def test_syntax_and_exact_download_verifier(self):
        source = SCRIPT.split("<<'WINPOINT_PY'\n",1)[1].split("\nWINPOINT_PY\n",1)[0]+"\n"
        self.assertEqual(source, (HERE.parent/"appimage-installer/bootstrap.py").read_text())
        for shell in SHELLS:
            sp.run(shell+['-n', HERE/'install.sh'],check=True)

    def test_complete_real_sh_offline_and_inherited_stdin(self):
        # Keep the actual Python call, unpacker and installer PTY. Stub only the download and OS check.
        fixture=runpy.run_path(str(HERE/'test_install.py'))
        archive=fixture['pack']()
        fake=("native_arch=lambda:'x86_64'\nenvironment=lambda:[]\nrelease=lambda:('winpoint-1.2.3',('fixture',42,'unused'))\n"
              f"download=lambda *a,output:output.write({archive!r})\n")
        script=SCRIPT.replace('if __name__ == "__main__":',fake+'if __name__ == "__main__":')
        script=script.replace('/usr/bin/sudo --','exit 92 #')
        with tempfile.TemporaryDirectory() as home:
            local=Path(home,'downloaded script.sh')
            local.write_text(script)
            for shell in SHELLS:
                for args in [[str(local),'--lang','nl'],['-c',script,'--','--lang','nl']]:
                    result=terminal(shell+args,{'HOME':home,'PATH':'/usr/bin:/bin'})
                    self.assertEqual(result.returncode,37,result.stderr)
                    self.assertEqual(Path(home,'fixture-args').read_text(),'--lang nl')
                    self.assertEqual(sorted(p.name for p in Path(home).iterdir()),[local.name,'fixture-args'])


class Dependencies(unittest.TestCase):
    def execute(self, *, arch=False, missing=('python3',), mode='normal', args=(), lang='en',
                tty=True, answer='yes', shell=SHELLS[0], os_id=None, version='26.04', **extra):
        with tempfile.TemporaryDirectory() as home:
            root=Path(home)
            display=socket.socket(socket.AF_UNIX)
            self.addCleanup(display.close)
            display.bind(str(root/'wayland-7'))
            env=dict(HOME=home,PATH='/usr/bin:/bin',LANG=lang,MODE=mode,MARK=home+'/flag',
                     XDG_RUNTIME_DIR=home,WAYLAND_DISPLAY='wayland-7',XDG_SESSION_TYPE='wayland',
                     XDG_CURRENT_DESKTOP='Hyprland' if arch else 'ubuntu:GNOME',
                     HYPRLAND_INSTANCE_SIGNATURE='test' if arch else '')
            env.update(WORD_SIZE='64',DEB_ARCH='amd64')
            env.update(extra)
            def stub(name,text):
                f=root/name
                f.write_text('#!/bin/sh\nset -eu\n'+text+'\n')
                f.chmod(0o700)
            for name in ['gnome-shell','hyprctl','Hyprland','bash','curl']:
                if name not in missing:stub(name,'exit 0')
            if 'python3' not in missing:stub('python3','[ "$MODE" != minimal ] || [ -e "$MARK" ]')
            os_id=os_id or ('omarchy' if arch else 'ubuntu')
            (root/'os-release').write_text(f'ID="{os_id}"\nVERSION_ID=\'{version}\'\n')
            if arch:(root/'arch-release').touch()
            stub('id','echo "${CURRENT_UID:-1000}"')
            stub('uname','echo "${ARCH:-Linux x86_64}"')
            stub('getconf','[ "$1" = LONG_BIT ] && echo "$WORD_SIZE"')
            stub('dpkg','[ "$1" = --print-architecture ] && echo "$DEB_ARCH"')
            manager='pacman' if arch else 'apt-get'
            if manager not in missing:
                stub(manager,'''
echo "$*" >>"$HOME/calls"
[ "$MODE" != offline ] || exit 100
if [ "$1" = -Qq ]; then
    [ "$MODE" = no-db ] || printf '%s\\n' glibc hyprland base
    exit 0
fi
[ "$MODE" != empty ] || exit 0
if [ "$1" = --simulate ]; then
    case "$MODE" in
      upgrade) echo "Inst libc6 [2.4] (2.5 Ubuntu [$DEB_ARCH])" ;;
      changed)
        if [ -e "$MARK" ]; then ver=2.6; else ver=2.5; fi
        touch "$MARK"
        echo "Inst libc6 [2.4] ($ver Ubuntu [$DEB_ARCH])" ;;
      downgrade) echo "The following packages will be DOWNGRADED:" ;;
      remove) echo "Remv bash [5.1]" ;;
      purge) echo "Purg unrelated [1]" ;;
      pending) echo "Conf unrelated (5.0)" ;;
      foreign) echo "Inst libc6 (2.5 Debian [amd64])"; exit 0 ;;
      malformed) echo "Inst bad [unrecognized]" ;;
    esac
    while [ "$1" != install ]; do shift; done
    shift
    echo "Inst libextra (3.4 Ubuntu [$DEB_ARCH])"
    for name; do echo "Inst $name (3.14 Ubuntu [$DEB_ARCH])"; done
    for name; do echo "Conf $name (3.14 Ubuntu [$DEB_ARCH])"; done
    if [ "$MODE" = race ]; then
        if [ -e "$MARK" ]; then echo "Inst added (5.0 [amd64])"; fi
        touch "$MARK"
    fi
else
    case " $* " in *" --print "*) :;; *) exit 92;; esac
    case "$MODE" in
      upgrade) echo glibc ;;
      exclude) echo hyprland ;;
      malformed) echo 'not a package' ;;
      foreign) echo extra; exit 0 ;;
    esac
    echo libextra
    for arg; do case "$arg" in bash|curl|python) echo "$arg";; esac; done
fi
''')
            if 'sudo' not in missing:
                stub('sudo','''
[ -t 0 ]
echo "$*" >>"$HOME/privileged"
[ "$MODE" != denied ] || exit 1
[ "$MODE" != incomplete ] || exit 0
touch "$MARK"
for tool in bash curl python3; do
    if [ ! -e "$HOME/$tool" ]; then
        printf '#!/bin/sh\\nexit 0\\n' >"$HOME/$tool"
        chmod +x "$HOME/$tool"
    fi
done
''')
            # No test-only path switches in the shipped bootstrap.
            code=SCRIPT.split(MARKER)[0] + 'printf "READY <%s>\\n" "$*"\n'
            for command in ['bash','curl','python3','apt-get','pacman','sudo','id','uname','getconf','dpkg','gnome-shell',
                            'hyprctl','Hyprland','hyprland']:
                code=code.replace('/usr/bin/'+command,home+'/'+command)
            for path in ['/etc/os-release','/usr/lib/os-release','/etc/arch-release']:
                code=code.replace(path,home+'/'+Path(path).name)
            for dangerous in ['/usr/bin/apt-get','/usr/bin/pacman','/usr/bin/sudo','https://']:
                self.assertNotIn(dangerous,code)
            script=root/'install.sh'
            script.write_text(code)
            result=terminal(shell+[script,*args],env,answer,tty)
            def read(name):
                return (root/name).read_text().replace(home,'ROOT') if (root/name).exists() else ''
            return result, read('privileged'), read('calls')

    def test_only_requested_tools_and_simulation_before_sudo(self):
        for shell in SHELLS:
            for arch in [False,True]:
                for missing in [('curl',),('bash',),('python3',),('bash','curl','python3')]:
                    with self.subTest(shell=shell,arch=arch,missing=missing):
                        r,actual,calls=self.execute(shell=shell,arch=arch,missing=missing,answer='j',args=('--lang','nl'))
                        self.assertEqual(r.returncode,0,r.stderr)
                        self.assertIn('READY <--lang nl>',r.stdout)
                        self.assertIn('libextra',r.stderr)
                        targets=' '.join('python' if arch and name=='python3' else name for name in missing)
                        base=('pacman -S --needed --ignore hyprland --noconfirm' if arch else
                              'apt-get --yes --no-install-recommends --no-upgrade --no-remove install')
                        self.assertEqual(actual,f'-- ROOT/{base} {targets}\n')
                        self.assertEqual(calls.count('--print-format %n' if arch else '--simulate'),2)
                        self.assertNotIn('-Sy',calls)

    def test_arm64_dependency_consent(self):
        for arch in (False, True):
            for machine in ("aarch64", "arm64"):
                args = dict(arch=arch, ARCH="Linux "+machine, DEB_ARCH="arm64",
                            missing=("bash","curl","python3"))
                with self.subTest(arch=arch, machine=machine):
                    result, privileged, calls = self.execute(**args)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertEqual(calls.count("--print-format %n" if arch else "--simulate"), 2)
                    self.assertTrue(privileged.endswith("bash curl python\n" if arch else "bash curl python3\n"))
                    for refusal in (dict(mode="offline"), dict(mode="upgrade",answer="no"), dict(answer="no")):
                        result, privileged, _ = self.execute(**args, **refusal)
                        self.assertNotEqual(result.returncode, 0)
                        self.assertFalse(privileged)

    def test_ubuntu_dependency_update_consent(self):
        for shell in SHELLS:
            for answer in ("y", "no"):
                with self.subTest(shell=shell,answer=answer):
                    r,privileged,calls=self.execute(shell=shell,mode="upgrade",answer=answer)
                    self.assertIn("libc6 (2.4 → 2.5)", r.stderr)
                    self.assertEqual(r.returncode==0,answer=="y",r.stderr)
                    self.assertEqual(bool(privileged),answer=="y")
                    self.assertEqual(calls.count("--simulate"),2 if answer=="y" else 1)

    def test_complete_fast_path_and_partial_python(self):
        self.assertEqual(self.execute(missing=(),tty=False,WAYLAND_DISPLAY='')[1:],('',''))
        r,sudo,_=self.execute(missing=(),mode='minimal')
        self.assertEqual(r.returncode,0,r.stderr)
        self.assertTrue(sudo.endswith('install python3\n'))

    def test_reject_unsafe_transactions(self):
        for arch in (False,True):
            modes=['foreign','empty','malformed','offline']
            modes+=['upgrade','no-db','exclude'] if arch else ['changed','downgrade','remove','pending','purge','race']
            for mode in modes:
                with self.subTest(arch=arch,mode=mode):
                    r,sudo,_=self.execute(arch=arch,mode=mode)
                    self.assertNotEqual(r.returncode,0)
                    self.assertFalse(sudo,(mode,r))
                    self.assertIn('plan',r.stderr)

    def test_deny_before_packages(self):
        cases=[dict(tty=False),dict(CURRENT_UID='0'),dict(ARCH='Linux armv7l'),dict(os_id='debian'),
               dict(ARCH='Linux aarch64',DEB_ARCH='amd64'),dict(ARCH='Linux x86_64',DEB_ARCH='arm64'),
               dict(ARCH='Linux arm64',WORD_SIZE='32',arch=True),dict(WORD_SIZE='32'),
               dict(version='24.04'),dict(WAYLAND_DISPLAY='wayland-0'),dict(WAYLAND_DISPLAY=''),
               dict(XDG_SESSION_TYPE='x11'),dict(XDG_CURRENT_DESKTOP='KDE'),dict(HYPRLAND_INSTANCE_SIGNATURE='oops'),
               dict(arch=True,HYPRLAND_INSTANCE_SIGNATURE=''),dict(arch=True,missing=('python3','hyprctl')),
               dict(missing=('python3','apt-get')),dict(missing=('bash','sudo')),
               dict(args=('--version',)),dict(args=('--lang','bogus'))]
        for case in cases:
            with self.subTest(case=case):
                r,sudo,calls=self.execute(**case)
                self.assertNotEqual(r.returncode,0)
                self.assertFalse(sudo or calls)
        r,sudo,calls=self.execute(args=('--help',),tty=False,WAYLAND_DISPLAY='')
        self.assertEqual(r.returncode,0)
        self.assertFalse(sudo or calls)

    def test_declined_failed_and_success_without_tools(self):
        for answer in ['','n','no','anything']:
            r,sudo,calls=self.execute(answer=answer,lang='nl_NL.UTF-8')
            self.assertFalse(sudo)
            self.assertIn('Geannuleerd',r.stderr)
        for mode in ['denied','incomplete']:
            r,sudo,calls=self.execute(mode=mode)
            self.assertTrue(sudo)
            self.assertNotEqual(r.returncode,0)
            self.assertNotIn('READY',r.stdout)
            self.assertIn('try again',r.stderr)


if __name__=='__main__':
    unittest.main(verbosity=2)
