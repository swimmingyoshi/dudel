"""The Linux package's installer, its .dudel file type and its file modes."""
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
import xml.etree.ElementTree as ElementTree

REPOSITORY = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPOSITORY / "scripts"))
from package_linux import INSTALL_FILES, archive_entry

TYPE = "application/x-dudel"
TOOLS = ("update-mime-database", "update-desktop-database", "xdg-mime")


def find_bash():
    """Bash, but on Windows only Git's: the one in System32 starts WSL."""
    if os.name != "nt":
        return shutil.which("bash")
    git = shutil.which("git")
    candidates = [folder / "bin" / "bash.exe" for folder in Path(git).resolve().parents] if git else []
    return next((str(path) for path in candidates if path.is_file()), None)


BASH = find_bash()


class LinuxPackageTests(unittest.TestCase):
    def test_only_programs_and_folders_are_executable(self):
        def mode(name, kind=tarfile.REGTYPE):
            info = tarfile.TarInfo(name)
            info.type = kind
            return archive_entry(info).mode
        for name in ("dudel", "install.sh"):
            self.assertEqual(mode(f"dudel-1-linux-x64/{name}"), 0o755)
        for name in ("dudel-mime.xml", "dudel.desktop", "dudel.png", "docs/dudel"):
            self.assertEqual(mode(f"dudel-1-linux-x64/{name}"), 0o644)
        self.assertEqual(mode("dudel-1-linux-x64/docs", tarfile.DIRTYPE), 0o755)

    def test_the_file_type_matches_what_projects_start_with(self):
        spec = "{http://www.freedesktop.org/standards/shared-mime-info}"
        kind = ElementTree.parse(REPOSITORY / "scripts/linux/dudel-mime.xml").getroot().find(f"{spec}mime-type")
        self.assertEqual(kind.get("type"), TYPE)
        self.assertEqual([glob.get("pattern") for glob in kind.iter(f"{spec}glob")], ["*.dudel"])
        rules = [(int(m.get("offset")), m.get("value").encode().decode("unicode_escape").encode())
                 for m in kind.iter(f"{spec}match")]
        source = "".join((REPOSITORY / "crates/dudel-core/src" / name).read_text(encoding="utf-8")
                         for name in ("tile_project.rs", "binary_project.rs", "storage.rs"))
        headers = [text.encode().decode("unicode_escape").encode("latin-1")
                   for text in re.findall(r'MAGIC: &\[u8\] = b"(DUDL[^"]+)"', source)]
        self.assertGreaterEqual(len(headers), 8)
        for header in headers:
            for offset, value in rules:
                self.assertEqual(header[offset:offset + len(value)], value, header)
        self.assertIn(f"MimeType={TYPE};\n", (REPOSITORY / "scripts/linux/dudel.desktop").read_text(encoding="utf-8"))


@unittest.skipUnless(BASH, "needs bash")
class InstallerTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        # A space, because home folders can have one.
        self.root = Path(temporary.name) / "a home"
        self.package, self.home, self.tools = (self.root / name for name in ("package", "home", "tools"))
        for folder in (self.package, self.home, self.tools):
            folder.mkdir(parents=True)
        for source, installed in INSTALL_FILES:
            shutil.copy2(REPOSITORY / source, self.package / installed)
        (self.package / "dudel").write_bytes(b"#!/bin/sh\n")
        self.data = self.home / "data"
        self.defaults = self.home / "config" / "mimeapps.list"
        self.defaults.parent.mkdir()
        self.log = self.root / "calls"

    def fake_tools(self, body):
        """Stand-ins for the desktop's tools, so a test never touches the real ones."""
        for tool in TOOLS:
            (self.tools / tool).write_bytes(f'#!/bin/sh\necho "{tool} $*" >> "$CALLS"\n{body}\n'.encode())
            (self.tools / tool).chmod(0o755)

    def install(self, *arguments):
        environment = dict(os.environ, HOME=self.home.as_posix(), XDG_DATA_HOME=self.data.as_posix(),
                           XDG_CONFIG_HOME=self.defaults.parent.as_posix(), CALLS=self.log.as_posix(),
                           TOOLS=self.tools.as_posix())
        script = 'PATH="$(cd "$TOOLS" && pwd):$PATH"; exec bash "$0" "$@"'
        done = subprocess.run([BASH, "-c", script, (self.package / "install.sh").as_posix(), *arguments],
                              env=environment, capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stderr)

    def installed(self):
        return sorted(p.relative_to(self.home).as_posix() for p in self.home.rglob("*") if p.is_file())

    def test_install_then_uninstall_leaves_only_what_was_there(self):
        self.fake_tools("")
        other = "[Default Applications]\nimage/png=viewer.desktop\n"
        self.defaults.write_bytes(other.encode())
        self.install()
        self.assertEqual(self.installed(), [
            ".local/bin/dudel", "config/mimeapps.list", "data/applications/dudel.desktop",
            "data/icons/hicolor/256x256/apps/dudel.png", "data/mime/packages/dudel.xml"])
        entry = (self.data / "applications/dudel.desktop").read_text(encoding="utf-8")
        self.assertRegex(entry, r'(?m)^Exec="[^"]*/\.local/bin/dudel" %F$')
        calls = self.log.read_text(encoding="utf-8")
        self.assertIn(f"xdg-mime default dudel.desktop {TYPE}\n", calls)
        self.assertLess(calls.index("update-desktop-database"), calls.index("xdg-mime default"))

        self.defaults.write_bytes(f"{other}{TYPE}=dudel.desktop\n".encode())
        self.log.unlink()
        self.install("--uninstall")
        self.assertEqual(self.installed(), ["config/mimeapps.list"])
        self.assertEqual(self.defaults.read_bytes().decode(), other)
        self.assertIn("update-mime-database", self.log.read_text(encoding="utf-8"))

    def test_another_default_program_is_kept(self):
        self.fake_tools('[ "$1" = query ] && echo other.desktop')
        self.defaults.write_bytes(f"{TYPE}=other.desktop\n".encode())
        self.install()
        self.assertNotIn("xdg-mime default", self.log.read_text(encoding="utf-8"))
        self.install("--uninstall")
        self.assertEqual(self.defaults.read_bytes().decode(), f"{TYPE}=other.desktop\n")

    def test_failing_tools_do_not_stop_it(self):
        self.fake_tools("exit 1")
        self.install()
        self.install("--uninstall")
        self.assertEqual(self.installed(), [])


if __name__ == "__main__":
    unittest.main()
