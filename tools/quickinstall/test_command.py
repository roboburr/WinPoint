"""Run only fake curl/wget in an isolated PATH. No requests or package installs."""
from pathlib import Path
import tempfile
import unittest

from test_deps import SHELLS, terminal

COMMAND=Path(__file__).with_name('website-command.txt').read_text().strip()


class BrowserFallback(unittest.TestCase):
    def try_command(self, shell, curl=None, wget=None):
        with tempfile.TemporaryDirectory() as home:
            folder=Path(home)
            (folder/'sh').symlink_to('/bin/sh')
            for name,status in [('curl',curl),('wget',wget)]:
                if status is None:
                    continue
                args='-fsSL' if name=='curl' else '-qO-'
                exe=folder/name
                payload='echo DANGEROUS_PARTIAL' if status else 'test -t 0 || exit 94; echo VALID_'+name
                exe.write_text(f'''#!/bin/sh
[ "$#" = 2 ] && [ "$1" = "{args}" ] && [ "$2" = https://winpoint.nl/install.sh ] || exit 97
echo {name} >> "$HOME/calls"
echo '{payload}'
exit {status}
''')
                exe.chmod(0o700)
            command = COMMAND
            if Path(shell[0]).name == "busybox":
                # Standalone ash can dispatch its own wget applet before PATH.
                # Shadow both commands explicitly even for the absent-tool cases.
                prefix = "sh -c '"
                self.assertTrue(command.startswith(prefix))
                stubs = ('curl() { "$HOME/curl" "$@"; }; '
                         'wget() { "$HOME/wget" "$@"; }; ')
                command = prefix + stubs + command[len(prefix):]
            r=terminal(shell+['-c',command],dict(HOME=home,PATH=home))
            calls=folder/'calls'
            self.assertNotIn('DANGEROUS_PARTIAL',r.stdout+r.stderr)
            return r,(calls.read_text().splitlines() if calls.exists() else [])

    def test_partial_download_never_executed(self):
        for shell in SHELLS:
            for curl,wget,expected in [(0,0,'curl'),(18,0,'wget'),(None,0,'wget'),
                                       (18,4,None),(18,None,None),(None,4,None),(None,None,None)]:
                with self.subTest(shell=shell,curl=curl,wget=wget):
                    r,calls=self.try_command(shell,curl,wget)
                    self.assertEqual(calls,(['curl'] if curl is not None else [])+
                                           (['wget'] if wget is not None and curl!=0 else []))
                    if expected:
                        self.assertEqual(r.returncode,0,r.stderr)
                        self.assertEqual(r.stdout,'VALID_'+expected+'\n')
                    else:
                        self.assertEqual(r.returncode,1)
                        self.assertEqual(r.stdout,'')
                        self.assertIn('sh ./install.sh',r.stderr)
                        self.assertIn('https://winpoint.nl/install.sh',r.stderr)


if __name__=='__main__':
    unittest.main(verbosity=2)
