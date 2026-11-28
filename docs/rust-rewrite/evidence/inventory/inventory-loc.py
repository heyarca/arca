"""Run as python3 inventory-loc.py REV from the Arca repo root."""
from collections import Counter
import subprocess
import sys

rev = sys.argv[1]
paths = subprocess.check_output(["git", "ls-tree", "-r", "--name-only", "-z", rev]).decode().split("\0")
counts = Counter()
blobs = Counter()
rows = []
for path in paths:
    if not path.startswith("apps/arca/") or not path.endswith(".swift"):
        continue
    parts = path.split("/")[2:]
    if len(parts) >= 5 and parts[0] == "Packages" and parts[2] in ("Sources", "Tests"):
        group = ("module" if parts[2] == "Sources" else "package test", f"{parts[1]}/{parts[3]}")
    elif parts[:2] == ["ArcaVoice", "Features"]:
        group = ("feature", parts[2] if len(parts) > 3 else "(direct files)")
    elif parts[0].endswith("Tests"):
        group = ("Xcode test", parts[0])
    elif parts[0] == "ArcaVoice":
        group = ("app shell", parts[1] if len(parts) > 2 else "(direct files)")
    elif parts[0] in {"ArcaMax", "ArcaVoiceWatch", "ArcaVoiceWidgets", "ArcaVoiceShare", "CallLab"}:
        group = ("other target", parts[0])
    else:
        continue
    source = subprocess.check_output(["git", "show", f"{rev}:{path}"]).decode("utf-8")
    loc = sum(bool(line.strip()) for line in source.splitlines())
    counts[group] += loc
    blobs[group] += 1
    rows.append((group, path, loc))
print(f"Revision: {rev}\nKind\tName\tSwift files\tNon-blank Swift LOC")
for group in sorted(counts):
    print(*group, blobs[group], counts[group], sep="\t")
print("\nTotals by kind")
for kind in sorted({g[0] for g in counts}):
    print(kind, sum(blobs[g] for g in counts if g[0] == kind), sum(counts[g] for g in counts if g[0] == kind), sep="\t")
print("\nPer-file results")
for group, path, loc in rows:
    print(*group, path, loc, sep="\t")
