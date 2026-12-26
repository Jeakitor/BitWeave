"""Pack the built `bitweave` program for a release, with every licence text it needs.

    cargo build --release --locked --target <target>
    python package.py <target> <system name, such as windows-x64> [folder with the program]

Writes dist/bitweave-<version>-<system name>.zip (Windows) or .tar.gz into this folder.
"""

import json
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent


def output(*command):
    return subprocess.run(command, cwd=HERE, check=True, stdout=subprocess.PIPE,
                          encoding="utf-8").stdout


def linked_packages(target):
    """(version of BitWeave, the packages that end up in the program for this target)"""
    data = json.loads(output("cargo", "metadata", "--locked", "--format-version", "1",
                             "--filter-platform", target))
    root = data["resolve"]["root"]
    nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
    found, todo = set(), [root]
    while todo:
        package = todo.pop()
        if package not in found:
            found.add(package)
            todo += [d["pkg"] for d in nodes[package]["deps"]
                     if any(kind["kind"] is None for kind in d["dep_kinds"])]  # None: not build or dev
    packages = {p["id"]: p for p in data["packages"]}
    return packages[root]["version"], sorted((packages[i] for i in found - {root}),
                                             key=lambda p: p["name"])


def licence_texts(packages):
    parts = ["BitWeave contains the packages below, and the Rust standard library "
             "(see RUST-LIBRARY-LICENSES.html).\n"]
    for p in packages:
        files = [f for f in sorted(Path(p["manifest_path"]).parent.iterdir())
                 if f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE"))]
        # nearly all offer a choice of MIT or Apache 2.0; MIT is used here
        files = [f for f in files if "MIT" in f.name.upper()] or files
        if not files or not ("MIT" in p["license"] or p["license"] == "Apache-2.0"):
            sys.exit(f"check the licence of {p['name']} {p['version']} by hand: {p['license']}")
        for f in files:
            parts.append(f"\n{'=' * 70}\n{p['name']} {p['version']} ({p['license']})\n"
                         f"{p['repository'] or ''}\n\n{f.read_text(encoding='utf-8')}")
    return "".join(parts)


def main():
    target, system = sys.argv[1:3]
    program = "bitweave.exe" if "windows" in target else "bitweave"
    folder = Path(sys.argv[3]) if len(sys.argv) > 3 else HERE / "target" / target / "release"
    version, packages = linked_packages(target)
    name = f"bitweave-{version}-{system}"
    rust_licences = Path(output("rustc", "--print", "sysroot").strip(),
                         "share", "doc", "rust", "COPYRIGHT-library.html")

    (HERE / "dist").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        texts = Path(tmp, "licences")
        texts.write_text(licence_texts(packages), encoding="utf-8", newline="\n")
        files = {program: folder / program, "README.md": HERE.parent / "README.md",
                 "LICENSE": HERE.parent / "LICENSE", "NOTICE": HERE.parent / "NOTICE",
                 "THIRD-PARTY-LICENSES.txt": texts, "RUST-LIBRARY-LICENSES.html": rust_licences}
        if "musl" in target:  # the C library is part of the program
            files["MUSL-LICENSE.txt"] = HERE / "licenses" / "musl.txt"
        if "windows" in target:
            path = HERE / "dist" / f"{name}.zip"
            with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
                for inside, source in files.items():
                    z.write(source, f"{name}/{inside}")
        else:
            path = HERE / "dist" / f"{name}.tar.gz"
            with tarfile.open(path, "w:gz") as t:
                for inside, source in files.items():
                    info = t.gettarinfo(source, f"{name}/{inside}")
                    info.mode = 0o755 if inside == program else 0o644
                    info.uid = info.gid = 0
                    info.uname = info.gname = ""  # not the name of whoever builds it
                    with open(source, "rb") as f:
                        t.addfile(info, f)
    print(f"{path.name}: {path.stat().st_size} bytes, {len(packages)} packages")


if __name__ == "__main__":
    main()
