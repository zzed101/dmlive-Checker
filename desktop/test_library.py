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

    def test_offline_sync(self):
        import reader, io, json
        from urllib.parse import parse_qs, urlsplit
        row = self.records[self.name]
        concert = reader.title(row, True)
        rev, fail = 1, True
        parsed = []
        def request(url):
            if url.endswith("photo.jpg"):
                if fail:
                    raise OSError("offline")
                return io.BytesIO(b"image")
            params = parse_qs(urlsplit(url).query)
            if params["action"] == ["query"]:
                self.assertEqual(params["titles"][0].split("|"), [self.title, concert])
                data = {"query":{"pages":[{"title":self.title,"lastrevid":rev},
                                          {"title":concert,"lastrevid":2}]}}
            else:
                source = "pageid" in params
                parsed.append(source)
                data = {"parse":{"revid":rev if source else 2,
                                 "text":f'<p>Notes {rev}</p><img src="/photo.jpg">'}}
            return io.BytesIO(json.dumps(data).encode())
        sync = reader.Offline()
        with patch.object(core,"request",request), patch.object(sync.stop,"wait",return_value=False):
            sync.sync(self.root,[row,row])
            self.assertEqual(len(sync.issues),2)
            fail = False
            sync.sync(self.root,[row])
            self.assertFalse(sync.issues)
            rev = 3
            sync.sync(self.root,[row])
            self.assertEqual(parsed,[True,False,True])
        with patch.object(core,"request",side_effect=AssertionError("network used")):
            for parent,notes in [(True,"Notes 1"),(False,"Notes 3")]:
                article = reader.fetch(self.root,row,parent)
                self.assertEqual(article[2],notes)
                self.assertEqual(article[3][0][1],b"image")

    def test_batch_percentages(self):
        with ZipFile(self.path, "w") as archive:
            archive.writestr("a", bytes(2 << 20))
            archive.writestr("b", bytes(1 << 20))
        events = []
        core.extract(self.path, True, lambda *args: events.append(args))
        self.assertEqual([(file, archive) for _,_,file,archive in events],
                         [(50,16),(100,33),(100,50),(50,66),(100,83),(100,100)])
        self.assertFalse(self.path.exists())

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

    def test_parallel_download(self):
        from io import BytesIO
        data = bytes(range(251))*17000
        out = self.root / "parts"
        samples = []
        def serve(url, **headers):
            start, end = map(int, headers["Range"][6:].split("-"))
            result = BytesIO(data[start:end+1])
            result.status = 206
            result.headers = {"ETag":'"edition1"', "Content-Range":f"bytes {start}-{end}/{len(data)}"}
            if end:
                self.assertEqual(headers["If-Range"], '"edition1"')
            return result
        with patch.object(core, "request", side_effect=serve) as request:
            core.transfer("test", out, 3, lambda n, total: samples.append(n))
            self.assertEqual(out.read_bytes(), data)
            self.assertEqual(request.call_count, 4)
            self.assertEqual(samples, sorted(samples))
            self.assertEqual(samples[-1],len(data))

    def test_changed_etag(self):
        from io import BytesIO
        def serve(url, **headers):
            result = BytesIO(b"x")
            result.status = 206
            result.headers = {"ETag": '"new"' if "If-Range" in headers else '"old"',
                              "Content-Range":headers["Range"].replace("=", " ")+"/5000000"}
            return result
        with patch.object(core, "request", side_effect=serve):
            with self.assertRaisesRegex(ValueError, "changed"):
                core.transfer("test", self.root/"partial", 2, None)

    def test_single_stream_fallback(self):
        from io import BytesIO
        def serve(url, **headers):
            result = BytesIO(b"complete")
            result.status = 200
            result.headers = {"Content-Length":"8"}
            return result
        with patch.object(core, "request", side_effect=serve) as request:
            out = self.root / "fallback"
            core.transfer("test", out, 4, None)
            self.assertEqual(out.read_bytes(), b"complete")
            self.assertEqual(request.call_count,2)
            self.assertEqual(request.call_args.kwargs,{})

    def test_login_opt_in(self):
        import preferences
        import plistlib
        for mac in (True, False):
            with patch.object(preferences,"MAC",mac):
                path = self.root / ("test.plist" if mac else "test.desktop")
                preferences.set_login(path, True)
                if mac:
                    self.assertIn("--minimized", plistlib.loads(path.read_bytes())["ProgramArguments"])
                else:
                    self.assertIn("--minimized",path.read_text())
                preferences.set_login(path, False)
                self.assertFalse(path.exists())
                path.write_bytes(b"custom")
                with self.assertRaises(ValueError):
                    preferences.set_login(path, False)
                self.assertEqual(path.read_bytes(),b"custom")

    def test_export_images(self):
        import reader
        pics = [("https://dmlive.wiki/a/sample.png", b"first"),
                ("https://dmlive.wiki/b/sample.png", b"second")]
        reader.export_images(self.root, pics)
        self.assertEqual((self.root/"01 - sample.png").read_bytes(), b"first")
        self.assertEqual((self.root/"02 - sample.png").read_bytes(), b"second")
        with self.assertRaises(FileExistsError):
            reader.export_images(self.root, pics[::-1])
        self.assertEqual((self.root/"01 - sample.png").read_bytes(), b"first")

    def test_extract_from_download_history(self):
        from transfers import Transfer
        task = Transfer()
        opts = dict(saved_zip=str(self.path), saved_size=self.path.stat().st_size, delete=True)
        with patch.object(core,"request",side_effect=AssertionError("unexpected network request")):
            paths = task.work(self.root,self.name,self.records[self.name],opts)
            self.assertIn(self.path,paths)
            self.assertIn(self.path.with_suffix(""),paths)
            self.assertEqual((self.path.with_suffix("")/"a/b.txt").read_bytes(),b"sample")

    def test_bulk_review_preserves_unrelated_data(self):
        for folder in ("Tour", ".dmlive-job.work"):
            sub = self.root / folder
            sub.mkdir()
            (sub/"other.ZIP").write_bytes(self.path.read_bytes())
        items,issues = core.find_zips(self.root,{self.name})
        self.assertEqual(len(items),1)
        self.assertEqual(len(issues),1)
        path,stamp=items[0]
        core.extract_checked(self.root,path,stamp,False)
        self.assertTrue(path.exists())
        self.assertEqual(core.find_zips(self.root,{self.name})[0],[])
        with self.assertRaises(ValueError):
            self.path.write_bytes(b"changed")
            core.extract_checked(self.root,self.path,stamp,True)
        self.assertTrue(self.path.exists())

    def test_retry_resumes_incomplete_range(self):
        from io import BytesIO
        data = bytes(range(251))*17000
        out = self.root / "parts"
        starts=[]
        def serve(url, **headers):
            start,end=map(int,headers["Range"][6:].split("-"))
            starts.append(start)
            result=BytesIO(data[start:100] if start==0 and end>100 else data[start:end+1])
            result.status=206
            result.headers={"ETag":'"edition1"',"Content-Range":f"bytes {start}-{end}/{len(data)}"}
            return result
        with patch.object(core,"request",side_effect=serve):
            core.transfer("test",out,5,None)
        self.assertIn(100,starts)
        self.assertEqual(out.read_bytes(),data)
