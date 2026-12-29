"""Build a newest-first changelog from stable release tags and the candidate."""
import json
from pathlib import Path
import re
import subprocess
import sys


def git(*args):
    return subprocess.check_output(
        ["git", "-C", sys.argv[1], *args], encoding="utf-8"
    ).splitlines()


build = int(sys.argv[2])
tags = {}
for line in sys.stdin:
    match = re.fullmatch(r"v0\.2\.(\d+)", line.strip())
    if match and int(match[1]) < build:
        tags[int(match[1])] = match[0]
tags[build] = "HEAD"
changes = []
previous = None
for number, tag in sorted(tags.items()):
    span = f"{previous}..{tag}" if previous else tag
    titles = git("log", "--format=%s", span, "--")
    changes.append({"number": number, "titles": titles or ["Rebuilt the Windows app."]})
    previous = tag

Path("changes.json").write_text(json.dumps(changes[::-1]), encoding="utf-8")
for title in changes[-1]["titles"]:
    print(f"- {title}")
