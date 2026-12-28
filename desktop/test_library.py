from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile
import library_core as core


class Collection(unittest.TestCase):
    def setUp(self):
        self.temp = core.staging(tempfile.gettempdir())
        self.root = self.temp.__enter__().resolve()
        self.addCleanup(self.temp.__exit__, None, None, None)
        self.name = "dm2024-04-08.aud.foo.zip"
        self.path = self.root / self.name
        self.title = "2024-04-08 Lanxess-Arena, Cologne, Germany/Source 1"
        self.records = {self.name: [self.title, "", "1"]}
        with ZipFile(self.path, "w") as archive:
            archive.writestr("a/b.txt", b"sample")

    def test_extract_and_verify(self):
        core.extract(self.path, True)
        self.assertFalse(self.path.exists())
        self.assertEqual((self.path.with_suffix("") / "a/b.txt").read_bytes(), b"sample")

    def test_verify_failure_retains_zip(self):
        with patch.object(core, "verify", side_effect=ValueError("verification")):
            with self.assertRaises(ValueError):
                core.extract(self.path, True)
        self.assertTrue(self.path.is_file())

    def test_path_escape(self):
        with ZipFile(self.path, "w") as z:
            z.writestr("../escaped", b"bad")
        with self.assertRaises(ValueError):
            core.extract(self.path, True)
        self.assertTrue(self.path.is_file())
        self.assertFalse((self.root / "escaped").exists())

    def test_move_conflict(self):
        tour, event = core.event(self.name, self.title)
        self.assertIn("Memento Mori", tour)
        opts = {"tour": True, "concert": True, "routes": {tour: "2023-24"}}
        parent = self.root / "2023-24"
        parent.mkdir()
        moves, skipped = core.preview(self.root, self.records, opts)
        self.assertEqual((len(moves), skipped), (1, []))
        self.assertFalse((parent / event).exists())
        (parent / event).mkdir()
        target = parent / event / self.name
        target.write_bytes(b"existing")
        self.assertTrue(core.relocate(self.root, self.records, opts, moves))
        self.assertEqual(target.read_bytes(), b"existing")
        target.unlink()
        self.assertFalse(core.relocate(self.root, self.records, opts, moves))
        self.assertFalse(self.path.exists())
        self.assertEqual(core.scan(self.root, self.records), {self.name: [target]})

    def test_url(self):
        for url in ["https://example.net/downloads/file.zip", "https://media.dmlive.wiki/downloads/a%2Fb.zip"]:
            with self.assertRaises(ValueError):
                core.filename(url)
