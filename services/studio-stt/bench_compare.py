"""Compare transcripts: char agreement (1-CER after normalising spaces/punct), vs OpenAI and vs
ElevenLabs Scribe (independent reference, only for the two clips cut from the 10/28 recording)."""
import json
import re
import sys
from pathlib import Path

B = Path(__file__).parent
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


def scribe_text(offset: float, dur=300.0) -> str:
    d = json.load(open("/Users/octo/Downloads/voicememo-1028/transcript.json"))
    return "".join(w["text"] for w in d["words"] if w.get("start", 0) >= offset and w.get("end", 0) <= offset + dur)


def main(models):
    rows = []
    for oa in sorted((B / "openai").glob("*.json")):
        name = oa.stem
        o = json.load(open(oa))["text"]
        sp = B / "scribe" / f"{name}.json"
        ref = scribe_text(CLIPS[name]) if name in CLIPS else (json.load(open(sp))["text"] if sp.exists() else None)
        row = {"clip": name, "openai_chars": len(norm(o))}
        if ref:
            row["openai_vs_scribe"] = round(agree(o, ref), 1)
        for m in models:
            p = B / "out" / m / f"{name}.json"
            if not p.exists():
                continue
            d = json.load(open(p))
            row[f"{m}_vs_openai"] = round(agree(d["text"], o), 1)
            row[f"{m}_xrt"] = round(d["duration"] / d["elapsed"], 1)
            row[f"{m}_chars"] = len(norm(d["text"]))
            if ref:
                row[f"{m}_vs_scribe"] = round(agree(d["text"], ref), 1)
        rows.append(row)
        print(json.dumps(row, ensure_ascii=False))
    json.dump(rows, open(B / "results.json", "w"), ensure_ascii=False, indent=1)


if __name__ == "__main__":
    main(sys.argv[1:])
