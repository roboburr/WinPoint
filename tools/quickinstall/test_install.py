"""Offline regression checks for the quick installer. No real install, session change or network."""
import hashlib
import io
import json
import os
from pathlib import Path
import pty
import subprocess
import sys
import tarfile
import tempfile
import types
import unittest
from unittest.mock import patch

SCRIPT = Path(__file__).with_name("install.sh").read_text()
wp = types.ModuleType("quick_install")
exec(compile(SCRIPT.split("<<'WINPOINT_PY'\n", 1)[1].split("\nWINPOINT_PY\n", 1)[0], "install.sh", "exec"), wp.__dict__)
TAG = "v1.2.3"
TOP = "winpoint-1.2.3"
NAME = TOP+"-linux-x86_64.tar.gz"
URL = f"{wp.RELEASES}/download/{TAG}/{NAME}"


def elf(arch):
    header = bytearray(64)
    header[:7] = b"\x7fELF\x02\x01\x01"
    header[16:18] = (3).to_bytes(2, "little")
    header[18:20] = {"x86_64": 62, "aarch64": 183}[arch].to_bytes(2, "little")
    return bytes(header)


def pack(extra=None, arch="x86_64", binaries=None):
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz") as tar:
        for folder in (TOP, TOP+"/scripts", TOP+"/bin"):
            info = tarfile.TarInfo(folder)
            info.type = tarfile.DIRTYPE
            tar.addfile(info)
        if binaries is None:
            binaries = {"win11-shell": elf(arch)}
        for name, body in binaries.items():
            info = tarfile.TarInfo(TOP+"/bin/"+name)
            info.mode = 0o755
            info.size = len(body)
            tar.addfile(info, io.BytesIO(body))
        info = tarfile.TarInfo(TOP+"/scripts/install.sh")
        script = b'''#!/bin/sh
set -eu
test -t 0 || exit 98
test -z "${WIN11_BUILD_DIR:-}${WIN11_NATIVE_BUILD_DIR:-}${WIN11_NO_SESSION:-}" || exit 97
printf '%s' "$*" > "$HOME/fixture-args"
exit 37
'''
        info.mode = 0o755
        info.size = len(script)
        tar.addfile(info, io.BytesIO(script))
        if extra:
            for name, kind, link in extra:
                member = tarfile.TarInfo(name)
                member.type = kind
                member.linkname = link
                tar.addfile(member)
    return buf.getvalue()


class Response(io.BytesIO):
    status = 200
    headers = {}


class QuickInstall(unittest.TestCase):
    def setUp(self):
        wp.NL = False
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.root = Path(d.name)
        self.kernel = self.enterContext(patch.object(wp.platform, "machine", return_value="x86_64"))
        self.abi = "x86_64"
        read_arch = wp.elf_arch
        def read_abi(path):
            return self.abi if path == Path("/proc/self/exe") else read_arch(path)
        self.enterContext(patch.object(wp, "elf_arch", read_abi))
        self.archive = pack()
        self.checksum = (hashlib.sha256(self.archive).hexdigest()+"  "+NAME+"\n").encode()
        self.data = dict(tag_name=TAG, draft=False, prerelease=False, html_url=f"{wp.RELEASES}/tag/{TAG}", assets=[
            dict(name=NAME+suffix, browser_download_url=URL+suffix, state="uploaded", size=len(body),
                 digest="sha256:"+hashlib.sha256(body).hexdigest())
            for suffix, body in (("", self.archive), (".sha256", self.checksum))
        ])
        self.requests = []
        self.fixtures = {}
        def request(req, timeout):
            self.requests.append(req.full_url)
            return Response({wp.LATEST:json.dumps(self.data).encode(), URL:self.archive, URL+".sha256":self.checksum, **self.fixtures}[req.full_url])
        mock = patch.object(wp.urllib.request, "build_opener")
        mock.start().return_value.open.side_effect = request
        self.addCleanup(mock.stop)

    def arm_pair(self, **pack_options):
        name = TOP+"-linux-aarch64.tar.gz"
        url = f"{wp.RELEASES}/download/{TAG}/{name}"
        archive = pack(arch="aarch64", **pack_options)
        checksum = (hashlib.sha256(archive).hexdigest()+"  "+name+"\n").encode()
        for suffix, payload in (("", archive), (".sha256", checksum)):
            self.fixtures[url+suffix] = payload
            self.data["assets"].append(dict(
                name=name+suffix, browser_download_url=url+suffix, state="uploaded",
                size=len(payload), digest="sha256:"+hashlib.sha256(payload).hexdigest()))
        return url

    def test_native_pair_only_regardless_of_order(self):
        arm_url = self.arm_pair()
        for _ in range(2):
            self.data["assets"].reverse()
            for machine, arch, url in (("aarch64","aarch64",arm_url), ("arm64","aarch64",arm_url),
                                       ("x86_64","x86_64",URL)):
                with self.subTest(machine=machine):
                    self.kernel.return_value, self.abi = machine, arch
                    self.requests.clear()
                    top, asset = wp.release()
                    self.assertEqual(top, TOP)
                    self.assertEqual(wp.download(*asset), self.archive if url == URL else self.fixtures[url])
                    self.assertEqual(self.requests, [wp.LATEST, url+".sha256", url])

    def test_missing_native_pair_never_falls_back(self):
        self.arm_pair()
        x86, arm = self.data["assets"][:2], self.data["assets"][2:]
        for machine, native, other in (("aarch64",arm,x86), ("x86_64",x86,arm)):
            self.kernel.return_value = self.abi = machine
            wrong_url = dict(native[0], browser_download_url=other[0]["browser_download_url"])
            for pair in ([], native[:1], native[1:], native*2, [wrong_url,native[1]]):
                with self.subTest(machine=machine, pair=pair), patch.dict(self.data, assets=other+pair):
                    self.requests.clear()
                    with self.assertRaisesRegex(ValueError, machine):
                        wp.release()
                    self.assertEqual(self.requests, [wp.LATEST])

    def test_architecture_check_before_network(self):
        for kernel, abi in (("x86_64","aarch64"), ("aarch64","x86_64"), ("armv7l",None),
                            ("riscv64","riscv64"), ("arm64",None)):
            self.kernel.return_value, self.abi = kernel, abi
            with self.subTest(kernel=kernel, abi=abi), self.assertRaises(ValueError):
                wp.release()
            self.assertFalse(self.requests)

    def test_arm_metadata_does_not_authorise_foreign_executables(self):
        self.kernel.return_value = self.abi = "aarch64"
        native, foreign = elf("aarch64"), elf("x86_64")
        for binaries in ({}, {"win11-shell": foreign}, {"win11-shell": native, "helper": foreign},
                         {"win11-shell": native[:20]}, {"win11-shell": native[:4]+b"\x01"+native[5:]},
                         {"win11-shell": native[:5]+b"\x02"+native[6:]}):
            with self.subTest(binaries=binaries), patch.dict(self.data,assets=list(self.data["assets"])), \
                 patch.object(wp,"environment",return_value=[]), patch.object(Path,"home",return_value=self.root), \
                 patch.object(sys,"argv",["quick"]), patch.object(wp.subprocess,"run") as run, \
                 patch.object(sys,"stdout",io.StringIO()):
                self.arm_pair(binaries=binaries)
                with self.assertRaises(ValueError):
                    wp.main()
                run.assert_not_called()
                self.assertEqual(list(self.root.iterdir()), [])

    def test_ubuntu_and_hyprland_mock_install(self):
        arm_url = self.arm_pair()
        is_file = Path.is_file
        def desktop_file(path):
            return path in (Path("/usr/bin/gnome-shell"),Path("/etc/arch-release")) or is_file(path)
        for machine, url in (("aarch64",arm_url), ("x86_64",URL)):
            self.kernel.return_value = self.abi = machine
            for distro, version in (("ubuntu","26.04"), ("ubuntu","26.10"), ("arch","rolling"), ("omarchy","4.6.1")):
                options = ["--lang", "en"]
                env = dict(XDG_SESSION_TYPE="wayland", WAYLAND_DISPLAY="wayland-0", XDG_CURRENT_DESKTOP="ubuntu:GNOME")
                if distro != "ubuntu":
                    options.insert(0,"--hyprland")
                    env.update(XDG_CURRENT_DESKTOP="Hyprland", HYPRLAND_INSTANCE_SIGNATURE="fake")
                release = dict(ID=distro, VERSION_ID=version)
                self.requests.clear()
                with self.subTest(machine=machine, distro=distro, version=version), \
                     patch.dict(os.environ,env,clear=True), patch.object(wp.os,"geteuid",return_value=1000), \
                     patch.object(wp.platform,"freedesktop_os_release",return_value=release), \
                     patch.object(sys.stdin,"isatty",return_value=True), patch.object(Path,"is_file",desktop_file), \
                     patch.object(wp.shutil,"which",return_value="/bin/fake"), patch.object(Path,"home",return_value=self.root), \
                     patch.object(sys,"argv",["quick","--lang","en"]), patch.object(sys,"stdout",io.StringIO()), \
                     patch.object(wp.subprocess,"run") as run:
                    run.return_value.returncode = 0
                    self.assertEqual(wp.main(),0)
                    run.assert_called_once()
                    self.assertEqual(run.call_args.args[0][1:], options)
                    self.assertEqual(self.requests, [wp.LATEST, url+".sha256", url])
                    self.assertEqual(list(self.root.iterdir()), [])

    def test_asset_pair_success(self):
        name, asset = wp.release()
        self.assertEqual(name, TOP)
        self.assertEqual(wp.download(*asset), self.archive)
        self.assertEqual(self.requests, [wp.LATEST, URL+".sha256", URL])

    def test_reject_foreign_unstable_or_unbounded_release(self):
        for field, value in (("tag_name","v1.2.3-rc"), ("tag_name","v01.2.3"), ("draft",True), ("prerelease",True),
                             ("html_url","https://example.org/release"), ("assets",None), ("assets",self.data["assets"] * 2)):
            with self.subTest(field=field), patch.dict(self.data,{field:value}), self.assertRaises(ValueError):
                wp.release()
        for asset in self.data["assets"]:
            for field,value in (("size",True), ("size",257<<20), ("digest",None), ("browser_download_url","https://example.org/a"),
                                ("state","open"), ("name","other")):
                with self.subTest(field=field), patch.dict(asset,{field:value}), self.assertRaises(ValueError):
                    wp.release()
        self.assertEqual(set(self.requests),{wp.LATEST})

    def test_reject_wrong_checksum_digest_and_name(self):
        self.checksum = b"x"*len(self.checksum)
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            wp.release()
        self.data["assets"][1]["digest"] = "sha256:"+hashlib.sha256(self.checksum).hexdigest()
        with self.assertRaisesRegex(ValueError, "checksum"):
            wp.release()
        self.assertNotIn(URL, self.requests)

    def test_reject_truncated_or_modified_body_and_clean_up(self):
        original = self.archive
        for invalid in [original[:-5], original+b"x", b"!" + original[1:]]:
            self.archive = invalid
            with patch.object(wp,"environment",return_value=[]), patch.object(Path,"home",return_value=self.root), \
                 patch.object(sys,"argv",["quick"]), patch.object(wp.subprocess,"run") as run, \
                 patch.object(sys,"stdout",io.StringIO()), self.assertRaises(ValueError):
                wp.main()
            run.assert_not_called()
            self.assertEqual(list(self.root.iterdir()),[])

    def test_reject_nonhttps_or_foreign_redirect(self):
        req = wp.urllib.request.Request(URL)
        for url in ("http://github.com/download", "https://example.org/a"):
            with self.assertRaises(ValueError):
                wp.SecureRedirect().redirect_request(req, None, 302, "", {}, url)

    def test_reject_unsafe_names_and_link_targets(self):
        attacks = [
            [("../escaped",tarfile.REGTYPE,"")],
            [("wrong/app",tarfile.REGTYPE,"")],
            [(TOP+"/scripts/../escaped",tarfile.REGTYPE,"")],
            [(TOP+"/scripts/install.sh",tarfile.REGTYPE,"")],
            [(TOP+"/bad",tarfile.SYMTYPE,"../../escaped")],
            [(TOP+"/bad",tarfile.SYMTYPE,"/etc/passwd")],
            [(TOP+"/bad",tarfile.LNKTYPE,TOP+"/scripts/install.sh")],
            [(TOP+"/alias",tarfile.SYMTYPE,"scripts"),(TOP+"/alias/member",tarfile.REGTYPE,"")],
            [(TOP+"/bin/alias",tarfile.SYMTYPE,"./win11-shell")],
            [(TOP+"/pipe",tarfile.FIFOTYPE,"")],
        ]
        for n, attack in enumerate(attacks):
            tmp = self.root/str(n)
            tmp.mkdir()
            source = tmp/"archive"
            source.write_bytes(pack(attack))
            with self.subTest(attack=attack), self.assertRaises((ValueError, tarfile.TarError)):
                wp.unpack(source,tmp/TOP)
            self.assertFalse((self.root/"escaped").exists())

    def test_preserve_exact_icon_link(self):
        source = self.root/"archive"
        source.write_bytes(pack([(TOP+"/icon.svg",tarfile.REGTYPE,""), (TOP+"/alias.svg",tarfile.SYMTYPE,"./icon.svg")]))
        wp.unpack(source,self.root/TOP)
        self.assertEqual(os.readlink(self.root/TOP/"alias.svg"), "./icon.svg")

    def test_preflight_and_denial_before_network_or_files(self):
        env = dict(XDG_SESSION_TYPE="wayland", WAYLAND_DISPLAY="wayland-0", XDG_CURRENT_DESKTOP="ubuntu:GNOME")
        distro = {"ID":"ubuntu", "VERSION_ID":"26.10"}
        with patch.dict(os.environ,env,clear=True), patch.object(wp.platform,"system",return_value="Linux") as system, \
             patch.object(wp.platform,"machine",return_value="x86_64") as arch, patch.object(wp.os,"geteuid",return_value=1000) as uid, \
             patch.object(wp.platform,"freedesktop_os_release",return_value=distro), patch.object(sys.stdin,"isatty",return_value=True) as tty, \
             patch.object(sys,"argv",["quick"]), patch.object(Path,"is_file",lambda p: p == Path("/usr/bin/gnome-shell")), \
             patch.object(wp.tempfile,"TemporaryDirectory") as tmp, patch.object(wp.subprocess,"run") as run:
            self.assertEqual(wp.environment(),[])
            with patch.dict(distro,VERSION_ID="26.04"):
                self.assertEqual(wp.environment(),[])
            for mock,val in ((arch,"aarch64"),(system,"Darwin"),(uid,0),(tty,False)):
                old = mock.return_value
                mock.return_value=val
                with self.assertRaises(ValueError):
                    wp.main()
                mock.return_value=old
            for field,val in (("XDG_SESSION_TYPE","x11"),("XDG_CURRENT_DESKTOP","KDE"),("WAYLAND_DISPLAY","")):
                with patch.dict(os.environ,{field:val}), self.assertRaises(ValueError):
                    wp.main()
            for dist in ({"ID":"fedora"},{"VERSION_ID":"24.04"},{"ID":"arch"}):
                with patch.dict(distro,dist), self.assertRaises(ValueError):
                    wp.main()
            with patch.dict(distro,ID="arch"), patch.dict(os.environ, HYPRLAND_INSTANCE_SIGNATURE="fake"), \
                 patch.object(Path,"is_file",lambda p:p==Path("/etc/arch-release")), patch.object(wp.shutil,"which",return_value="/bin/fake"):
                self.assertEqual(wp.environment(),["--hyprland"])
            tmp.assert_not_called()
            run.assert_not_called()
            self.assertEqual(self.requests,[])

    def test_real_bash_entrypoint_inherits_pty_language_status_and_cleanup(self):
        # Replace network and desktop detection only. The child is an isolated executable fixture.
        fake = (f"native_arch=lambda:'x86_64'\nenvironment=lambda:['--hyprland']\nrelease=lambda:({TOP!r},('fixture',{len(self.archive)},'unused'))\n"
                f"download=lambda *a,output:output.write({self.archive!r})\n")
        script = SCRIPT.replace('if __name__ == "__main__":', fake+'if __name__ == "__main__":')
        script = script.replace('/usr/bin/sudo --','exit 92 #')
        master,slave = pty.openpty()
        try:
            for lang in ("nl","en",""):
                flags = ["--lang",lang] if lang else []
                result = subprocess.run(["bash","-c",script,"--",*flags],stdin=slave,capture_output=True,timeout=12,
                                        env=dict(os.environ,HOME=str(self.root),WIN11_NO_SESSION="1",WIN11_BUILD_DIR="ignored",WIN11_NATIVE_BUILD_DIR="ignored"))
                self.assertEqual(result.returncode,37,result.stderr)
                self.assertEqual((self.root/"fixture-args").read_text()," ".join(["--hyprland",*flags]))
                self.assertEqual([p.name for p in self.root.iterdir()],["fixture-args"])
        finally:
            os.close(slave)
            os.close(master)


if __name__=="__main__":
    unittest.main(verbosity=2)
