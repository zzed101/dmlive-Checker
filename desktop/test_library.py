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
    def test_select_individual_move_and_keep_other(self):
        opts = {"concert": True}
        self.path.with_suffix("").mkdir()
        moves, skipped = core.preview(self.root, self.records, opts)
        self.assertEqual(len(moves), 2)
        self.assertFalse(skipped)
        self.assertFalse(core.relocate(self.root, self.records, opts, moves[1:]))
        self.assertTrue(moves[0][1].exists())
        self.assertFalse(moves[1][1].exists())
        self.assertTrue(moves[1][2].exists())

    def test_legacy_and_conflicting_shows(self):
        self.path.unlink()
        (self.root / "dm2024-04-08.aud.foo (re-transfer)").mkdir()
        opts = {"concert": True, "pattern": "[%date%] %CITY%{, %state%} - %venue%"}
        moves, skipped = core.preview(self.root, self.records, opts)
        self.assertEqual(moves[0][2].parent.name, "[2024-04-08] COLOGNE - Lanxess-Arena")
        self.records["dm2024-04-08.aud.other.zip"] = ["2024-04-08 Other venue/Source 1", "", "2"]
        moves, skipped = core.preview(self.root, self.records, opts)
        self.assertFalse(moves)
        self.assertTrue(skipped)

    def test_folder_pattern_escape(self):
        for fmt in ["../%date%", "%date%/%city%", "%invalid%", "%date%{"]:
            with self.assertRaises(ValueError):
                core.destination(self.root, self.name, self.title, {"concert": True, "pattern": fmt})

    def test_cached_article(self):
        import reader
        from io import BytesIO
        import json
        doc = {"parse": {"revid": 3, "text": '<h2>Notes</h2><p>Concert</p><img src="/x.png"><h2>Watch</h2><p>Video</p>'}}
        row = self.records[self.name]
        with patch.object(core, "request", side_effect=[BytesIO(json.dumps(doc).encode()), BytesIO(b"image")]) as request:
            article = reader.fetch(self.root, row, True)
            self.assertEqual(reader.fetch(self.root, row, True), article)
            self.assertEqual(request.call_count, 2)
            self.assertIn("Concert", article[2])
            self.assertNotIn("Video", article[2])
            self.assertEqual(article[3][0][1], b"image")

    def test_metadata(self):
        self.assertEqual(core.features.properties("dm2024-04-08.stl.DPA4061.0.flac2496.zip"),
                         ("Audience", "FLAC", "FLAC", "24 bit / 96 kHz"))
        self.assertEqual(core.features.properties("dm2024-04-08.AmazonMusic.webcast.h265.1080p.zip"),
                         ("Pro-shot", "Unknown", "HEVC", "1080p"))

