"""Compare transcripts: char agreement (1-CER after normalising spaces/punct), vs OpenAI and vs
ElevenLabs Scribe (independent reference, only for the two clips cut from the 10/28 recording)."""
import argparse
import json
import re
from pathlib import Path
CLIPS = {  # name -> (scribe offset seconds) for clips with a Scribe reference
    "c1_yuan_lunch": 2640, "c2_yuan_lunch_b": 600,
}


def norm(s: str) -> str:
    s = s.lower()
    return re.sub(r"[\s\.,!?;:\"'“”‘’()\[\]{}\-…~·]", "", s)


def lev(a: str, b: str) -> int:
    if len(a) < len(b):
        a, b = b, a
    prev = list(range(len(b) + 1))
    for i, ca in enumerate(a, 1):
        cur = [i] + [0] * len(b)
        for j, cb in enumerate(b, 1):
            cur[j] = min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (ca != cb))
        prev = cur
    return prev[-1]


def agree(hyp: str, ref: str) -> float:
    h, r = norm(hyp), norm(ref)
    if not r:
        return 0.0
    return max(0.0, 1 - lev(h, r) / len(r)) * 100


def scribe_text(words: list, offset: float, duration: float = 300.0) -> str:
    return "".join(w["text"] for w in words if w.get("start", 0) >= offset and w.get("end", 0) <= offset + duration)


def read_json(path: Path):
    return json.loads(path.read_text(encoding="utf-8"))


def main(data_dir: Path, models: list[str], scribe_source: Path | None = None):
    words = read_json(scribe_source)["words"] if scribe_source else None
    rows = []
    for oa in sorted((data_dir / "openai").glob("*.json")):
        name = oa.stem
        o = read_json(oa)["text"]
        sp = data_dir / "scribe" / f"{name}.json"
        if sp.is_file():
            ref = read_json(sp)["text"]
        elif words is not None and name in CLIPS:
            ref = scribe_text(words, CLIPS[name])
        else:
            ref = None
        row = {"clip": name, "openai_chars": len(norm(o))}
        if ref:
            row["openai_vs_scribe"] = round(agree(o, ref), 1)
        for m in models:
            p = data_dir / "out" / m / f"{name}.json"
            if not p.exists():
                continue
            d = read_json(p)
            row[f"{m}_vs_openai"] = round(agree(d["text"], o), 1)
            row[f"{m}_xrt"] = round(d["duration"] / d["elapsed"], 1)
            row[f"{m}_chars"] = len(norm(d["text"]))
            if ref:
                row[f"{m}_vs_scribe"] = round(agree(d["text"], ref), 1)
        rows.append(row)
        print(json.dumps(row, ensure_ascii=False))
    (data_dir / "results.json").write_text(json.dumps(rows, ensure_ascii=False, indent=1), encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--data-dir", type=Path, required=True, help="directory containing approved reference and output JSON")
    parser.add_argument("--scribe-source", type=Path, help="optional combined Scribe reference transcript")
    parser.add_argument("models", nargs="+")
    args = parser.parse_args()
    main(args.data_dir, args.models, args.scribe_source)
