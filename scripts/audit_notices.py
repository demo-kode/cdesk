"""Compare Cargo.lock and both native dependency graphs to the bundled notices."""
import json
import re
import subprocess
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def cargo(*args):
    return subprocess.check_output(["cargo", *args, "--locked", "--offline"], cwd=ROOT, text=True,
                                   encoding="utf8")


def normalized(s):
    return " ".join(s.split())


def audit():
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf8"))
    locked = {(p["name"], p["version"]) for p in lock["package"] if "source" in p}
    info = json.loads(cargo("metadata", "--format-version", "1"))
    packages = {(p["name"], p["version"]): p for p in info["packages"] if p["source"]}
    report = (ROOT / "THIRD-PARTY.txt").read_text(encoding="utf8")
    table = report.split("\n\n", 1)[0].splitlines()
    notices = normalized(report)
    active = set()
    for target in ("x86_64-pc-windows-msvc", "x86_64-unknown-linux-musl"):
        tree = cargo("tree", "--target", target, "-e", "normal,build", "--prefix", "none")
        names = set(re.findall(r"^([-\w]+) v([^\s]+)", tree, re.M)) & locked
        if not names:
            raise ValueError(f"No dependencies found for {target}")
        active.update(names)
        print(target, len(names), "dependencies including build tools")
    issues = []
    for key in sorted(locked):
        package = packages.get(key)
        name = " ".join(key)
        if not package or f"{name}   {package['license']}" not in table:
            issues.append(f"Check license entry for {name}")
        if key not in active or not package:
            continue
        folder = Path(package["manifest_path"]).parent
        for file in folder.rglob("*"):
            if not file.name.upper().startswith(("COPYING", "LICENSE", "NOTICE")) or not file.is_file():
                continue
            relative = file.relative_to(folder).as_posix()
            # libsqlite3-sys uses bundled sqlite3. SQLCipher is a separate build option.
            if key[0] == "libsqlite3-sys" and relative == "sqlcipher/LICENSE":
                if any("sqlcipher" in f for node in info["resolve"]["nodes"]
                       if node["id"] == package["id"] for f in node["features"]):
                    issues.append("SQLCipher enabled. Review its license separately.")
                continue
            if normalized(file.read_text(encoding="utf8")) not in notices:
                issues.append(f"Check notice for {name} {relative}")
    for font in (ROOT / "fonts").iterdir():
        if font.suffix in (".otf", ".ttf"):
            terms = font.with_name(font.name.split("-")[0] + "-OFL.txt")
            if "SIL OPEN FONT LICENSE" not in terms.read_text(encoding="utf8").upper():
                issues.append(f"Check {font.name}")
    if issues:
        raise SystemExit("\n".join(issues))
    print(len(locked), "locked licenses and", len(active), "distinct active dependencies checked")


if __name__ == "__main__":
    audit()
