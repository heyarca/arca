"""Derive the facts quoted in porting-plan.md from ./sources/. Run after fetch-sources.py: python3 derive-facts.py"""
import json, pathlib, re
src = pathlib.Path("sources")
def latest(name):
    rows = [json.loads(l) for l in (src/name).read_text().splitlines() if l.strip()]
    live = [r for r in rows if not r.get("yanked")]
    stable = [r for r in live if "-" not in r["vers"]]
    key = lambda r: tuple(int(x) for x in r["vers"].split("+")[0].split("."))
    top = max(stable, key=key) if stable else None
    return {"latest_stable": top and top["vers"], "rust_version": top and top.get("rust_version"), "last_index_row": live[-1]["vers"]}
print("## crates.io index")
for f in sorted(src.glob("crates-*.jsonl")): print(f.name, latest(f.name))
print("## crates.io licences")
for f in sorted(src.glob("cratesio-*.json")):
    j = json.loads(f.read_text()); vs = {v["num"]: v for v in j["versions"]}
    mv = j["crate"].get("max_stable_version") or j["crate"]["max_version"]
    print(j["crate"]["id"], mv, vs[mv]["license"], j["crate"].get("repository"))
print("## npm")
for f in sorted(src.glob("npm-*.json")):
    j = json.loads(f.read_text()); print(j["name"], j["version"], j.get("license"))
print("## Apple documentation JSON")
for f in sorted(src.glob("apple-*.json")):
    j = json.loads(f.read_text()); md = j.get("metadata", {})
    langs = sorted({t.get("interfaceLanguage") for v in j.get("variants", []) for t in v.get("traits", []) if t.get("interfaceLanguage")})
    print(f.name, md.get("title"), langs, [(p.get("name"), p.get("introducedAt")) for p in md.get("platforms", [])])
print("## rusqlite bundled FTS5 flag")
print([l.strip() for l in (src/"libsqlite3-sys-build.rs").read_text().splitlines() if "ENABLE_FTS5" in l])
print("## Tauri WebDriver page: macOS sentences")
html = (src/"tauri-webdriver.html").read_text()
text = re.sub(r"\s+", " ", re.sub(r"<[^>]+>", " ", html))
for m in re.finditer(r"macOS", text): print("...", text[max(0, m.start()-160): m.start()+160], "...")
print(re.findall(r"Last updated:\s*[A-Za-z]+ \d+, \d{4}", text))
