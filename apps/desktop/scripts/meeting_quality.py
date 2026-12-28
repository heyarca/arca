"""Offline speaker attribution on identical ASR turns, plus normalized CER.

Inputs are local, public or synthetic fixtures. Outputs contain counts only.
See docs/meeting-quality.md. This is not time-based DER.
"""
import argparse
from collections import Counter, defaultdict
from difflib import SequenceMatcher
from statistics import median
import json
from pathlib import Path
import unicodedata
import xml.etree.ElementTree as ET
import zipfile


def fold(text):
    return "".join(c for c in unicodedata.normalize("NFKC", text).casefold() if c.isalnum())


def distance(a, b):
    """Unit-cost Levenshtein distance with a bit vector per character (Myers)."""
    if len(a) > len(b):
        a, b = b, a
    if not a:
        return len(b)
    masks = defaultdict(int)
    for i, c in enumerate(a):
        masks[c] |= 1 << i
    plus, minus, cost = -1, 0, len(a)
    top = 1 << (cost - 1)
    for c in b:
        match = masks[c] | minus
        equal = (((match & plus) + plus) ^ plus) | match
        gain = minus | ~(equal | plus)
        loss = equal & plus
        cost += int(bool(gain & top)) - int(bool(loss & top))
        gain = (gain << 1) | 1
        plus = (loss << 1) | ~(equal | gain)
        minus = gain & equal
    return cost


def assignment(pairs):
    """Optimal one-to-one label mapping per file. No credit for abstentions."""
    reference = sorted({r for r, _ in pairs})
    if len(reference) > 12:
        raise ValueError("Use at most 12 reference speakers per recording")
    matrix = defaultdict(Counter)
    for truth, speaker in pairs:
        if speaker is not None:
            matrix[speaker][truth] += 1
    best = {0: (0, {})}
    for speaker, row in matrix.items():
        for mask, (value, mapping) in list(best.items()):
            for i, r in enumerate(reference):
                bit = 1 << i
                if not mask & bit and row[r]:
                    total = value + row[r]
                    target = mask | bit
                    if target not in best or total > best[target][0]:
                        best[target] = total, {**mapping, speaker: r}
    return max(best.values(), key=lambda item: item[0])[1]


def score(pairs, mapping=None):
    if mapping is None:
        mapping = assignment(pairs)
    correct = sum(mapping.get(speaker) == truth for truth, speaker in pairs)
    unknown = sum(speaker is None for _, speaker in pairs)
    return dict(rows=len(pairs), correct=correct, unknown=unknown, wrong=len(pairs) - correct - unknown)


def coverage(start, end, turns, key):
    votes = Counter()
    for turn in turns:
        duration = min(end, turn["endMs"]) - max(start, turn["startMs"])
        if duration > 0:
            votes[turn[key]] += duration
    return votes


def annotated_duration(start, end, turns):
    """Union of labelled intervals. Simultaneous speech counts once."""
    covered, last = 0, start
    for a, b in sorted((t["startMs"], t["endMs"]) for t in turns
                       if t["startMs"] < end and t["endMs"] > start):
        covered += max(0, min(b, end) - max(a, last))
        last = max(last, b)
    return covered


def dominant(start, end, reference, partial=False):
    if partial and 2 * annotated_duration(start, end, reference) < end - start:
        return None
    votes = coverage(start, end, reference, "who")
    if votes:
        speaker, weight = votes.most_common(1)[0]
        if weight * 5 >= sum(votes.values()) * 3:
            return speaker
    return None


def baseline_speaker(start, end, spans):
    # Match the original daemon's greatest unique overlap rule.
    top = coverage(start, end, spans, "voice").most_common(2)
    if top and (len(top) == 1 or top[0][1] > top[1][1]):
        return top[0][0]
    return None


def reference_scores(segments, reference, spans, partial=False):
    current, previous, short, switches = [], [], [], []
    prior, end = None, 0
    for row in segments:
        a, b = row["startMs"], row["endMs"]
        truth = dominant(a, b, reference, partial)
        if truth is not None:
            if b - a <= 2000:
                short.append(len(current))
            if prior is not None and prior != truth and a - end <= 2000:
                switches.append(len(current))
            current.append((truth, row.get("speakerNumber")))
            previous.append((truth, baseline_speaker(a, b, spans)))
        prior, end = truth, b
    result = dict(excluded=len(segments) - len(current), short={}, switch={})
    for label, pairs in (("candidate", current), ("baseline", previous)):
        # Do not remap voices to maximize performance on a small subset.
        mapping = assignment(pairs)
        result[label] = score(pairs, mapping)
        result["short"][label] = score([pairs[i] for i in short], mapping)
        result["switch"][label] = score([pairs[i] for i in switches], mapping)
    return result


def ami_reference(archive, name):
    rows = []
    with zipfile.ZipFile(archive) as z:
        for entry in z.namelist():
            if not entry.startswith("words/" + name + ".") or not entry.endswith(".words.xml"):
                continue
            speaker = entry.split(".")[1]
            for w in ET.fromstring(z.read(entry)):
                if w.tag != "w" or not {"starttime", "endtime"} <= w.attrib.keys():
                    continue
                a, b = (round(float(w.attrib[k]) * 1000) for k in ("starttime", "endtime"))
                if a < b:
                    rows.append(dict(startMs=a, endMs=b, who=speaker))
    return sorted(rows, key=lambda r: r["startMs"])


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def word_timing(reference, rows):
    """Match by text order, independent of the timestamps under test."""
    def indexed(turns):
        parts = [fold(row["text"]) for row in turns]
        return "".join(parts), [i for i, text in enumerate(parts) for _ in text]

    target, ref_ids = indexed(reference)
    text, row_ids = indexed(rows)
    hits = defaultdict(Counter)
    for a, b, size in SequenceMatcher(None, target, text, autojunk=False).get_matching_blocks():
        for j in range(size):
            hits[ref_ids[a + j]][row_ids[b + j]] += 1
    starts, ends, used = [], [], Counter()
    split = 0
    for i, turn in enumerate(reference):
        length = len(fold(turn["text"]))
        # Ignore stray characters that would pull the edge into a neighbor.
        links = [j for j, n in hits[i].items() if n >= min(2, length)]
        if not links or 2 * sum(hits[i][j] for j in links) < length:
            continue
        starts.append(abs(rows[min(links)]["startMs"] - turn["startMs"]))
        ends.append(abs(rows[max(links)]["endMs"] - turn["endMs"]))
        used.update(links)
        split += len(links) > 1
    return dict(startMs=starts, endMs=ends, merged=sum(n > 1 for n in used.values()),
                split=split, unaligned=len(reference) - len(starts))


def timing_totals(results):
    results = list(results)
    totals = {key: sum(r[key] for r in results) for key in ("merged", "split", "unaligned")}
    for key in ("startMs", "endMs"):
        values = sorted(v for r in results for v in r[key])
        totals[key] = dict(median=median(values) if values else None,
                           p90=values[(9 * len(values) - 1) // 10] if values else None,
                           over1s=sum(v > 1000 for v in values))
    totals["aligned"] = sum(len(r["startMs"]) for r in results)
    return totals


def channel_scores(segments, reference):
    """Score both streams independently but keep one label assignment per recording."""
    channels = ("mic", "system")
    if {r.get("channel") for r in reference} != set(channels) or any(
        r.get("channel") not in channels for r in segments
    ):
        raise ValueError("Expected mic and system references and channel-tagged ASR rows")
    labelled = all(r.get('who') not in (None, '') for r in reference)
    result, pairs = {"timing": {}}, []
    for channel in channels:
        truth = [r for r in reference if r["channel"] == channel]
        rows = [r for r in segments if r["channel"] == channel]
        result["timing"][channel] = word_timing(truth, rows)
        target = fold("".join(r["text"] for r in truth))
        if not target:
            raise ValueError(f"Empty reference text for {channel}")
        hypothesis = fold("".join(r["text"] for r in rows))
        uncovered = sum(2 * annotated_duration(t["startMs"], t["endMs"], rows)
                        < t["endMs"] - t["startMs"] for t in truth)
        unmatched = 0
        for row in rows:
            start, end = row["startMs"], row["endMs"]
            if not labelled:
                unmatched += end <= start or 2 * annotated_duration(start, end, truth) < end - start
                continue
            label = dominant(start, end, truth, partial=True)
            if label is None:
                unmatched += 1
            else:
                pairs.append((label, row.get("speakerNumber")))
        result[channel] = dict(characters=len(target), edits=distance(target, hypothesis),
                               turns=len(truth), uncovered=uncovered, unmatched=unmatched)
    if labelled:
        result["candidate"] = score(pairs)
    return result


def evaluate(path, ami, partial=False, channels=None):
    stem = path.name.removesuffix(".result.json")
    key = stem.removesuffix(".Mix-Headset") if ami else stem
    segments = read(path)["meeting"]["segments"]
    if channels is not None:
        return channel_scores(segments, read(channels / (key + ".json")))
    reference = ami_reference(ami, key) if ami else read(path.with_name(key + ".json"))
    if not reference or not segments:
        raise ValueError(f"Missing reference or ASR segments for {key}")
    # The replay always drops this ending from the baseline's name.
    spans = read(path.with_name(stem.removesuffix(".Mix-Headset") + ".old.spans"))
    result = reference_scores(segments, reference, spans, partial)
    if not ami and not partial:
        # Read speech with known text order. Exclude AMI's concurrent speakers from CER.
        target = fold("".join(r["text"] for r in reference))
        text = fold("".join(r["text"] for r in segments))
        result.update(characters=len(target), edits=distance(target, text))
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--ami", type=Path, help="AMI manual annotations zip, version 1.6.2")
    mode.add_argument("--channels", type=Path, metavar="REFERENCE_DIR",
                      help="Score dual-track capture using <stem>.json in this directory")
    mode.add_argument("--partial", action="store_true",
                      help="Sparse annotations. Require 50%% labelled time per ASR row and omit CER")
    parser.add_argument("recordings", nargs="+", type=Path, help="One or more .result.json files")
    args = parser.parse_args()
    if len({p.resolve() for p in args.recordings}) != len(args.recordings):
        parser.error("Duplicate recording")
    counts = [evaluate(p, args.ami, args.partial, args.channels) for p in args.recordings]
    if args.channels:
        groups, keys = (None,), ("mic", "system")
        totals = {"timing": {k: timing_totals(row["timing"][k] for row in counts) for k in keys}}
        if all("candidate" in row for row in counts):
            keys += ("candidate",)
    else:
        groups, keys, totals = (None, "short", "switch"), ("candidate", "baseline"), dict(short={}, switch={})
    for key in keys:
        for group in groups:
            combined = Counter()
            for row in counts:
                combined.update((row[group] if group else row)[key])
            (totals[group] if group else totals)[key] = dict(combined)
    for key in ("excluded", "characters", "edits"):
        if key in counts[0]:
            totals[key] = sum(row[key] for row in counts)
    print(json.dumps(dict(recordings=counts, totals=totals), indent=2))


if __name__ == "__main__":
    main()
