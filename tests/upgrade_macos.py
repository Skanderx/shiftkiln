"""Offline exercise for scripts/upgrade-macos after building target/Shiftkiln.app."""
from pathlib import Path
import fcntl
import os
import shutil
import subprocess
import tempfile
import unittest

PROJECT = Path(__file__).resolve().parents[1]
PACKAGE = Path(os.environ.get("CARGO_TARGET_DIR", PROJECT / "target")).resolve() / "Shiftkiln.app"


class Upgrade(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name).resolve()
        self.queue = self.home / "Library/Application Support/Shiftkiln"
        self.queue.mkdir(parents=True, mode=0o700)
        self.state = self.queue / "queue.json"
        self.state.write_bytes(b'{"version":5,"fixture":true}\n')
        self.app = self.home / "Applications/Shiftkiln.app"
        shutil.copytree(PACKAGE, self.app)
        self.cli = self.home / ".local/bin/shiftkiln"
        self.cli.parent.mkdir(parents=True)
        self.cli.symlink_to(self.app / "Contents/MacOS/shiftkiln-cli")

    def upgrade(self, package=PACKAGE):
        return subprocess.run([PROJECT / "scripts/upgrade-macos"],
                              env={"PATH": "/usr/bin:/bin:/usr/sbin:/sbin",
                                   "CARGO_TARGET_DIR": str(package.parent), "HOME": str(self.home)},
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)

    def test_either_lock_protects_the_existing_installation(self):
        before = self.app.stat().st_ino
        for name in ("worker.lock", "queue.lock"):
            with (self.queue / name).open("w") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX)
                result = self.upgrade()
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("busy", result.stderr)
            self.assertEqual(self.app.stat().st_ino, before)

    def test_corrupt_package_is_rejected(self):
        bad = self.home / "build/Shiftkiln.app"
        shutil.copytree(PACKAGE, bad)
        (bad / "Contents/MacOS/shiftkiln-cli").write_bytes(b"broken")
        before = self.app.stat().st_ino
        self.assertNotEqual(self.upgrade(bad).returncode, 0)
        self.assertEqual(self.app.stat().st_ino, before)

    def test_offline_upgrade_preserves_state_and_the_previous_app(self):
        before = self.app.stat().st_ino
        original = self.state.read_bytes()
        result = self.upgrade()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotEqual(self.app.stat().st_ino, before)
        self.assertEqual(self.state.read_bytes(), original)
        self.assertTrue(self.cli.is_file() and self.cli.is_symlink())
        backups = list((self.queue / "backups").iterdir())
        self.assertEqual(len(backups), 1)
        self.assertEqual((backups[0] / "queue.json").read_bytes(), original)
        self.assertEqual((backups[0] / "previous").stat().st_ino, before)


if __name__ == "__main__":
    unittest.main()
