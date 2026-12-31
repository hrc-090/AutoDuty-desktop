"""Collect the licenses of the dependencies in the locked build for a given target."""
import json
from pathlib import Path
import subprocess
import sys

metadata = json.loads(subprocess.check_output([
    "cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", sys.argv[1],
]))
nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
seen = set()


def visit(key):
    if key in seen:
        return
    seen.add(key)
    for dependency in nodes[key]["dependencies"]:
        visit(dependency)


visit(metadata["resolve"]["root"])
output = Path(sys.argv[2]) if len(sys.argv) > 2 else Path("release/NOTICE.txt")
with output.open("w", encoding="utf8") as notice:
    print(Path("fonts/OFL.txt").read_text(encoding="utf8"), file=notice)
    print("Lucide 0.577.0 https://lucide.dev", file=notice)
    print(Path("icons/lucide/LICENSE").read_text(encoding="utf8"), file=notice)
    for package in metadata["packages"]:
        if package["id"] not in seen or not package["source"]:
            continue
        path = Path(package["manifest_path"]).parent
        print(package["name"], package["version"], package["license"], package["repository"], file=notice)
        files = sorted(path.glob("LICENSE*")) + sorted(path.glob("COPYING*"))
        slint = path / "LICENSES/LicenseRef-Slint-Royalty-free-2.0.md"
        if slint.exists():
            files = [slint]
        for source in files:
            if source.is_file():
                print(source.read_text(encoding="utf8", errors="replace"), file=notice)
