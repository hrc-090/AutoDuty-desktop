"""Collect the actual Windows dependency graph and the bundled license texts."""
import json, subprocess, sys
from pathlib import Path
meta=json.loads(subprocess.check_output(['cargo','metadata','--locked','--format-version','1','--filter-platform',sys.argv[1]]))
nodes={n['id']:n for n in meta['resolve']['nodes']}
seen=set()
def visit(key):
    if key not in seen:
        seen.add(key)
        for dep in nodes[key]['dependencies']:
            visit(dep)
visit(meta['resolve']['root'])
with open('release/NOTICE.txt','w',encoding='utf8') as f:
    print(Path("fonts/OFL.txt").read_text(encoding="utf8"), file=f)
    for p in meta['packages']:
        if p['id'] not in seen or not p['source']:
            continue
        path=Path(p['manifest_path']).parent
        print(p['name'],p['version'],p['license'],p['repository'], file=f)
        files=sorted(path.glob('LICENSE*'))+sorted(path.glob('COPYING*'))
        if (path/'LICENSES/LicenseRef-Slint-Royalty-free-2.0.md').exists():
            files=[path/'LICENSES/LicenseRef-Slint-Royalty-free-2.0.md']
        for source in files:
            if source.is_file():
                print(source.read_text(encoding='utf8',errors='replace'),file=f)
