"""Fast release checks. No GitHub account, network or installer required."""

import hashlib
from pathlib import Path
import sys
import tarfile
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "packaging"))
sys.path.insert(0, str(ROOT / "scripts"))
import build  # noqa: E402
import check_release  # noqa: E402
import release  # noqa: E402


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name)

    def test_version_and_msi_bounds(self):
        for value in ("1.2.3", "0.21.0-alpha.62", "1.2.3-rc1", "0.1.65", "1.2.3-alpha.999"):
            (self.path / "Cargo.toml").write_text(f'[package]\nversion="{value}"')
            if value in ("1.2.3", "0.21.0-alpha.62"):
                self.assertEqual(release.version(self.path), value)
            else:
                with self.assertRaises(ValueError):
                    release.version(self.path)

    def test_stable_and_prerelease_downloads(self):
        for v in ("1.0.0", "0.21.0-alpha.62"):
            folder = self.path / v
            folder.mkdir()
            for name in release.filenames(v):
                (folder / name).write_bytes(name.encode())
            release.assemble(folder, v)
            sums = (folder / "SHA256SUMS").read_bytes()
            self.assertNotIn(b"\r", sums)
            self.assertEqual(len(sums.splitlines()), 3)
            for line in sums.decode().splitlines():
                sha, name = line.split("  ")
                self.assertNotIn("~", name)
                self.assertEqual(hashlib.sha256((folder / name).read_bytes()).hexdigest(), sha)

    def test_reject_bad_release_sets(self):
        v = release.version()
        files = [self.path / name for name in release.filenames(v)]
        for path in files:
            path.write_bytes(b"ok")
        for case in ("extra", "empty", "missing"):
            if case == "extra":
                (self.path / "stale.msi").touch()
            else:
                (self.path / "stale.msi").unlink(missing_ok=True)
                if case == "empty":
                    files[0].write_bytes(b"")
                else:
                    files[0].unlink()
            with self.assertRaises(ValueError):
                release.assemble(self.path, v)
            self.assertFalse((self.path / "SHA256SUMS").exists())

    def test_no_links_in_build_bundle(self):
        path = self.path / "bad.tar.gz"
        with tarfile.open(path, "w:gz") as stream:
            link = tarfile.TarInfo("link")
            link.type = tarfile.SYMTYPE
            link.linkname = "../external"
            stream.addfile(link)
        with self.assertRaisesRegex(ValueError, "Unsupported"):
            release.unpack(path, self.path / "extracted")

    def test_debian_directories_precede_children(self):
        from types import SimpleNamespace

        sample = self.path / "sample"
        sample.write_bytes(b"example")
        deb = build.deb(
            SimpleNamespace(out=self.path),
            {
                "usr/bin/cdesk-setup": sample,
                "usr/bin/cdesk-gnome": sample,
                "usr/share/doc/cdesk/GUIDE.md": sample,
            },
        )
        self.assertEqual(
            dict(check_release.deb_files(deb)),
            {"cdesk-setup": b"example", "cdesk-gnome": b"example", "GUIDE.md": b"example"},
        )
