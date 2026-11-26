"""Check docs/rust-rewrite/README.md and porting-plan.md.
1) every relative Markdown link resolves to a file, and its #anchor to a heading in that file;
2) every `path:line` citation points at lines that exist at the baseline commit.
Run from the repo root: python3 docs/rust-rewrite/evidence/plan/check-links.py [REV]"""
import pathlib, re, subprocess, sys
REV = sys.argv[1] if len(sys.argv) > 1 else "553394c85676abd7fabd488a95e0f331e7a8f40d"
base = pathlib.Path("docs/rust-rewrite")
SHORT = {"V/": "apps/arca/Packages/ArcaVoiceKit/Sources/", "F/": "apps/arca/ArcaVoice/Features/"}
def anchors(text):
    out, fence = set(), False
    for line in text.splitlines():
        if line.lstrip().startswith("```"): fence = not fence
        m = None if fence else re.match(r"^#{1,6}\s+(.*)$", line)
        if m:
            h = re.sub(r"[`*]", "", m.group(1).strip().lower())
            out.add(re.sub(r"[^\w\- ]", "", h).replace(" ", "-"))
    return out
def lines_at(path):
    r = subprocess.run(["git", "show", f"{REV}:{path}"], capture_output=True)
    return None if r.returncode else r.stdout.count(b"\n") + (not r.stdout.endswith(b"\n"))
bad = 0
for name in ["README.md", "porting-plan.md"]:
    text = (base/name).read_text()
    links = re.findall(r"\]\((\.{1,2}/[^)\s]+)\)", text)
    for link in links:
        target, _, frag = link.partition("#")
        f = (base/target).resolve()
        ok = f.exists() and (not frag or frag in anchors(f.read_text()))
        if not ok: bad += 1; print("BAD LINK", name, link)
    cites = re.findall(r"`((?:[A-Za-z0-9_.\-\[\]]+/)*[A-Za-z0-9_.\-]+\.[A-Za-z]+):([0-9][0-9,–\-]*)`", text)
    for path, spec in cites:
        full = path
        for k, v in SHORT.items():
            if path.startswith(k): full = v + path[len(k):]
        n = lines_at(full)
        top = max(int(x) for x in re.split(r"[,–\-]", spec) if x)
        if n is None or top > n: bad += 1; print("BAD CITE", name, path, spec, "file lines:", n)
    print(name, "lines", len(text.splitlines()), "relative links", len(links), "path:line cites", len(cites))
print("problems:", bad); sys.exit(1 if bad else 0)
