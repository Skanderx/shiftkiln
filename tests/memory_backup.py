"""The installer backs up private sources without modifying a live database."""
import os
import runpy
import sqlite3
import tempfile
import unittest
from contextlib import closing
from pathlib import Path

upgrade = runpy.run_path(str(Path(__file__).resolve().parents[1] / "scripts" / "upgrade-macos"))


class BackupTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve() / "Private queue"
        self.target = self.root / "backup"
        self.target.mkdir(parents=True)
        self.db = self.root / "memory.sqlite3"

    def save(self):
        upgrade["backup_memory"](self.root, self.target)

    def test_migration_from_queue_only_has_no_placeholder(self):
        self.save()
        self.assertFalse(self.db.exists())
        self.assertFalse(list(self.target.iterdir()))

    def test_backup_includes_committed_wal_and_is_owner_only(self):
        with closing(sqlite3.connect(self.db)) as conn:
            self.db.chmod(0o600)
            conn.execute("PRAGMA journal_mode=WAL")
            conn.execute("CREATE TABLE records (note TEXT)")
            conn.execute("INSERT INTO records VALUES ('First decision')")
            conn.commit()
            self.save()
            conn.execute("INSERT INTO records VALUES ('Later decision')")
            conn.commit()
        copied = self.target / self.db.name
        self.assertEqual(copied.stat().st_mode & 0o077, 0)
        with closing(sqlite3.connect(copied.as_uri() + "?mode=ro", uri=True)) as conn:
            self.assertEqual(conn.execute("SELECT * FROM records").fetchall(), [("First decision",)])

    def test_refuses_unexpected_memory_links(self):
        other = self.root / "other"
        other.touch(mode=0o600)
        self.db.symlink_to(other)
        with self.assertRaises(SystemExit):
            self.save()
        self.db.unlink()
        os.link(other, self.db)
        with self.assertRaises(SystemExit):
            self.save()
        self.assertFalse(list(self.target.iterdir()))


if __name__ == "__main__":
    unittest.main()
