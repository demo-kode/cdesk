"""Produce the matching offline source archive from a reviewed Git commit."""
import argparse
import hashlib
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]


def source(out, whisper):
    status = subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT)
    if status:
        raise SystemExit("Use a clean release checkout")
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
    pin = re.search(r"SHA256=([0-9a-f]{64})", (ROOT / "voice/CMakeLists.txt").read_text())[1]
    if hashlib.sha256(whisper.read_bytes()).hexdigest() != pin:
        raise SystemExit("Unexpected whisper.cpp archive")
    out.mkdir(parents=True, exist_ok=True)
    name = f"cdesk-{version}-source"
    path = out / (name + ".tar.gz")
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        root = Path(tmp) / name
        root.mkdir()
        export = Path(tmp) / "tree.tar"
        subprocess.run(["git", "archive", "--format=tar", "-o", export, "HEAD"], cwd=ROOT, check=True)
        with tarfile.open(export) as archive:
            archive.extractall(root, filter="data")
        config = subprocess.check_output(["cargo", "vendor", "--locked", "--offline",
                                         "--versioned-dirs", "vendor"], cwd=root)
        (root / ".cargo").mkdir()
        (root / ".cargo/config.toml").write_bytes(config)
        shutil.copyfile(whisper, root / "voice/whisper-source.tar.gz")
        subprocess.run(["cargo", "metadata", "--offline", "--locked", "--format-version", "1"],
                       cwd=root, stdout=subprocess.DEVNULL, check=True)
        with tarfile.open(path, "w:gz", compresslevel=5) as archive:
            archive.add(root, arcname=name)
    print(f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--whisper", type=Path, required=True, help="Pinned upstream source tarball")
    parser.add_argument("--out", type=Path, default=ROOT / "dist")
    args = parser.parse_args()
    source(args.out.resolve(), args.whisper.resolve())
