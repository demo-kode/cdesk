"""Prepare an offline source tree and assemble the four cdesk release assets."""

import argparse
import hashlib
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]


def version(root=ROOT):
    manifest = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    value = manifest["package"]["version"]
    match = re.fullmatch(
        r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-alpha\.(0|[1-9]\d*))?", value
    )
    if not match:
        raise ValueError(f"Expected X.Y.Z or X.Y.Z-alpha.N, got {value!r}")
    major, minor, patch, alpha = map(int, match.groups("0"))
    if major > 255 or minor > 255 or patch > 64 or alpha > 998:
        raise ValueError("Version exceeds the MSI upgrade scheme")
    return value


def filenames(v):
    return (
        f"cdesk-{v}-x64.msi",
        f"cdesk_{v.replace('-', '~')}-1_amd64.deb",
        f"cdesk-{v}-source.tar.gz",
    )


def pinned_voice(root):
    cmake = (root / "voice/CMakeLists.txt").read_text(encoding="utf-8")
    url = re.search(
        r"URL (https://codeload\.github\.com/ggml-org/whisper\.cpp/tar\.gz/refs/tags/v[\d.]+)",
        cmake,
    )
    sha = re.search(r"URL_HASH SHA256=([0-9a-f]{64})", cmake)
    if not url or not sha:
        raise ValueError("Missing whisper.cpp URL or SHA-256 pin")
    return url[1], sha[1]


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def prepare():
    """Fetch only the pinned source. source.py checks the hash before vendoring."""
    v = version()
    voice = ROOT / "target/whisper-source.tar.gz"
    voice.parent.mkdir(exist_ok=True)
    subprocess.run(
        [
            "curl",
            "--fail",
            "--show-error",
            "--silent",
            "--retry",
            "3",
            "--proto",
            "=https",
            "--output",
            voice,
            pinned_voice(ROOT)[0],
        ],
        check=True,
    )
    subprocess.run([sys.executable, ROOT / "packaging/source.py", "--whisper", voice], check=True)
    if "GITHUB_OUTPUT" in os.environ:
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as outputs:
            print(f"version={v}", file=outputs)


def unpack(archive, dest):
    """Build both platforms from the archive that will ship to users."""
    dest.mkdir(parents=True, exist_ok=False)
    with tarfile.open(archive) as tar:
        for member in tar:
            if not (member.isdir() or member.isfile()):
                raise ValueError("Unsupported archive entry")
            tar.extract(member, dest, filter="data")
    (source,) = dest.iterdir()
    if not source.is_dir() or archive.name != filenames(version(source))[2]:
        raise ValueError("Unexpected source version")
    voice = source / "voice/whisper-source.tar.gz"
    if digest(voice) != pinned_voice(source)[1]:
        raise ValueError("Unexpected whisper.cpp archive")
    with tarfile.open(voice) as tar:
        tar.extractall(dest / "upstream", filter="data")
    (upstream,) = (dest / "upstream").iterdir()
    upstream.rename(dest / "whisper")
    source.rename(dest / "src")


def assemble(folder, v):
    """Reject missing, stale, unexpected or empty artifacts before hashing."""
    expected = filenames(v)
    if {path.name for path in folder.iterdir()} != set(expected):
        raise ValueError(f"Expected exactly {expected}")
    for name in expected:
        path = folder / name
        if path.is_symlink() or not path.is_file() or not path.stat().st_size:
            raise ValueError(f"Unexpected or empty artifact {name}")
    # Use a portable download name. The internal Debian version retains its tilde.
    deb = folder / expected[1]
    if "~" in deb.name:
        deb.rename(folder / deb.name.replace("~", "-"))
    sums = "".join(f"{digest(path)}  {path.name}\n" for path in sorted(folder.iterdir()))
    (folder / "SHA256SUMS").write_bytes(sums.encode("ascii"))
    print(sums, end="")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("prepare")
    extract = commands.add_parser("unpack")
    extract.add_argument("archive", type=Path)
    extract.add_argument("dest", type=Path)
    final = commands.add_parser("assemble")
    final.add_argument("folder", type=Path)
    args = parser.parse_args()
    if args.command == "prepare":
        prepare()
    elif args.command == "unpack":
        unpack(args.archive, args.dest)
    else:
        assemble(args.folder, version())
