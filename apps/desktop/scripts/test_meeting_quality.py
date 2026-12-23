"""Synthetic counterexamples for the offline meeting benchmark."""
import json
from pathlib import Path
import random
import tempfile
import unittest
from meeting_quality import score, distance, dominant, reference_scores, fold, baseline_speaker, evaluate
from meeting_replay import paths

def turn(a, b, name, text=""):
    return dict(startMs=a, endMs=b, who=name, text=text)

class Tests(unittest.TestCase):
    def test_time_error_uses_the_words_in_each_turn_even_when_they_were_merged(self):
        from meeting_quality import channel_scores
        ref = [dict(turn(0, 2000, "A", "저도 동의합니다."), channel="mic"),
               dict(turn(3000, 8000, "B", "그러면 다음 안건으로."), channel="mic"),
               dict(turn(9000, 9200, "C", "네"), channel="system")]
        rows = [dict(startMs=2710, endMs=9000, channel="mic", speakerNumber=1,
                     text="저도 동의합니다. 그러면 다음 안건으로")]
        result = channel_scores(rows, ref)
        self.assertEqual(result["mic"]["edits"], 0)
        self.assertEqual(result["timing"]["mic"], dict(
            startMs=[2710, 290], endMs=[7000, 1000], merged=1, split=0, unaligned=0))
        self.assertEqual(result["timing"]["system"]["unaligned"], 1)

    def test_time_error_does_not_match_a_missed_turn_to_unrelated_speech(self):
        from meeting_quality import word_timing, timing_totals
        ref = [turn(1000, 2010, "A", "room for two"), turn(3100, 8000, "B", "cafe downstairs")]
        hyp = [turn(810, 1050, "x", "Room"), turn(1160, 2200, "x", "for TWO!"),
               turn(3100, 8000, "x", "Okay")]
        result = word_timing(ref, hyp)
        self.assertEqual(result, dict(startMs=[190], endMs=[190], merged=0, split=1, unaligned=1))
        totals = timing_totals([result, word_timing(ref, [])])
        self.assertEqual(totals["startMs"], dict(median=190, p90=190, over1s=0))
        self.assertEqual(totals["aligned"], 1)
        self.assertEqual(totals["unaligned"], 3)
        self.assertIsNone(timing_totals([word_timing(ref, [])])["startMs"]["p90"])

    def test_channels_without_speaker_ground_truth_only_measure_text_and_time(self):
        from meeting_quality import channel_scores
        ref = [dict(startMs=0, endMs=1000, channel="mic", text="안녕"),
               dict(startMs=1000, endMs=2000, channel="mic", text="하세요"),
               dict(startMs=300, endMs=800, channel="system", text="네")]
        rows = [dict(startMs=0, endMs=2000, channel="mic", speakerNumber=9, text="안녕하세요"),
                dict(startMs=2000, endMs=2400, channel="system", text="네")]
        scores = channel_scores(rows, ref)
        self.assertNotIn("candidate", scores)
        self.assertEqual(scores["mic"], dict(characters=5, edits=0, turns=2, uncovered=0, unmatched=0))
        self.assertEqual(scores["system"], dict(characters=1, edits=0, turns=1, uncovered=1, unmatched=1))
        ref[0]["who"] = "A"
        self.assertNotIn("candidate", channel_scores(rows, ref))
        for channel in ["mic", "system"]:
            self.assertEqual(channel_scores([], ref)[channel]["uncovered"], scores[channel]["turns"])

    def test_two_channels_keep_text_order_and_share_one_speaker_mapping(self):
        from meeting_quality import channel_scores
        ref = [dict(turn(0, 1000, "A", "안녕"), channel="mic"),
               dict(turn(300, 800, "B", "네"), channel="system"),
               dict(turn(1200, 2000, "A", "안건"), channel="mic")]
        rows = [dict(startMs=300, endMs=800, channel="system", speakerNumber=1, text="네"),
                dict(startMs=0, endMs=1000, channel="mic", speakerNumber=1, text="안녕"),
                dict(startMs=2001, endMs=2600, channel="mic", speakerNumber=3, text="네")]
        scores = channel_scores(rows, ref)
        self.assertEqual(scores["mic"], dict(characters=4, edits=2, turns=2, uncovered=1, unmatched=1))
        self.assertEqual(scores["system"], dict(characters=1, edits=0, turns=1, uncovered=0, unmatched=0))
        self.assertEqual(scores["candidate"], dict(rows=2, correct=1, wrong=1, unknown=0))
        # A complete channel dropout must count as deletions, not vanish from totals.
        missing = channel_scores(rows[1:], ref)
        self.assertEqual(missing["system"], dict(characters=1, edits=1, turns=1, uncovered=1, unmatched=0))
        with self.assertRaises(ValueError):
            channel_scores(rows, ref[:1])
        with self.assertRaises(ValueError):
            channel_scores(rows + [dict(rows[1], channel="unknown")], ref)

    def test_partial_requires_half_the_time_annotated_ignoring_duplicate_coverage(self):
        reference = [turn(0, 400, "A"), turn(100, 300, "B"), turn(1000, 1250, "A"),
                     turn(1750, 2000, "A")]
        segments = [dict(startMs=a, endMs=a + 1000, speakerNumber=1) for a in [0, 1000]]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "example.result.json"
            path.write_text(json.dumps(dict(meeting=dict(segments=segments))))
            path.with_name("example.json").write_text(json.dumps(reference[::-1]))
            path.with_name("example.old.spans").write_text("[]")
            metrics = evaluate(path, None, partial=True)
        self.assertEqual(metrics["candidate"], dict(rows=1, correct=1, wrong=0, unknown=0))
        self.assertEqual(metrics["excluded"], 1)
        self.assertNotIn("edits", metrics)
        self.assertNotIn("characters", metrics)

    def test_a_headset_mix_without_ami_annotations_finds_the_baseline_of_the_replay(self):
        with tempfile.TemporaryDirectory() as tmp:
            result, spans = paths(Path("ES2002a.Mix-Headset.wav"), Path(tmp))
            rows = [dict(startMs=0, endMs=1000, speakerNumber=1, text="hello")]
            result.write_text(json.dumps(dict(meeting=dict(segments=rows))))
            result.with_name("ES2002a.Mix-Headset.json").write_text(json.dumps([turn(0, 1000, "A", "hello")]))
            spans.write_text(json.dumps([dict(startMs=0, endMs=1000, voice="1")]))
            for partial in [False, True]:
                self.assertEqual(evaluate(result, None, partial)["baseline"]["correct"], 1)

    def test_distance_matches_dynamic_programming_for_multilingual_text(self):
        rng = random.Random(1221)
        for _ in range(80):
            a, b = ("".join(rng.choices("가나A42a마🙂", k=rng.randrange(140))) for _ in range(2))
            costs = list(range(len(b) + 1))
            for i, c in enumerate(a):
                new = [i + 1]
                for j, d in enumerate(b):
                    new.append(min(costs[j] + (c != d), new[-1] + 1, costs[j + 1] + 1))
                costs = new
            self.assertEqual(distance(a, b), costs[-1])

    def test_does_not_give_an_unknown_or_extra_voice_credit(self):
        self.assertEqual(score([("A","x"),("A","y"),("B","z"),("B",None)]),
                         dict(rows=4,correct=2,unknown=1,wrong=1))
        self.assertEqual(score([("A","2"),("B","1"),("B","1")])["correct"], 3)
        self.assertEqual(score([("A",None),("B",None)])["unknown"], 2)
        self.assertEqual(score([])["correct"], 0)
        self.assertEqual(score([("A","x")]*3+[("A","y")]*2+[("B","x")]*2)["correct"], 4)

    def test_no_speech_and_overlapping_turns_are_reported_separately(self):
        ref = [turn(0,1000,"A"), turn(950,2000,"B")]
        self.assertIsNone(dominant(100,100,ref))
        self.assertIsNone(dominant(2500,2900,ref))
        self.assertIsNone(dominant(960,990,ref))
        self.assertIsNone(dominant(800,1200,ref))
        self.assertEqual(dominant(0,1500,ref), "A")
        predicted = [dict(startMs=0,endMs=800,speakerNumber=2),dict(startMs=985,endMs=998,speakerNumber=1)]
        results = reference_scores(predicted,ref, [])
        self.assertEqual(results["candidate"],dict(rows=1,correct=1,wrong=0,unknown=0))
        self.assertEqual(results["baseline"]["unknown"],1)
        self.assertEqual(results["excluded"],1)

    def test_short_replies_use_the_mapping_from_the_whole_recording(self):
        rows = [(0, 3000, "A", 1), (3000, 5800, "B", 2), (5800, 8700, "B", 2),
                (8700, 10200, "A", 2), (10200, 12200, "A", None)]
        ref = [turn(a, b, name) for a, b, name, _ in rows]
        seg = [dict(startMs=a, endMs=b, speakerNumber=n) for a, b, _, n in rows]
        spans = [dict(startMs=a, endMs=b, voice=name) for a, b, name, _ in rows]
        counts = reference_scores(seg, ref, spans)
        self.assertEqual(counts["short"]["candidate"], dict(rows=2, correct=0, wrong=1, unknown=1))
        self.assertEqual(counts["short"]["baseline"]["correct"], 2)
        self.assertEqual(counts["switch"]["candidate"], dict(rows=2, correct=1, wrong=1, unknown=0))
        self.assertEqual(counts["switch"]["baseline"]["correct"], 2)

    def test_unlabelled_row_or_long_gap_is_not_a_known_speaker_change(self):
        ref = [turn(0, 500, "A"), turn(1200, 2000, "B"), turn(9000, 9900, "A")]
        rows = [dict(startMs=a, endMs=b) for a, b in [(0, 500), (500, 1000), (1200, 2000), (9000, 9900)]]
        counts = reference_scores(rows, ref, [])
        self.assertEqual(counts["switch"]["baseline"]["rows"], 0)
        self.assertEqual(counts["short"]["candidate"]["unknown"], 3)
        self.assertEqual(counts["excluded"], 1)

    def test_baseline_requires_a_unique_overlap_winner(self):
        spans=[dict(startMs=1,endMs=3,voice="1"),dict(startMs=2,endMs=4,voice="2")]
        self.assertIsNone(baseline_speaker(1,4,spans))
        self.assertEqual(baseline_speaker(2,4,spans),"2")

    def test_normalization_never_substitutes_a_specific_product_or_number(self):
        self.assertEqual(fold("  오늘, ArCa! ５"), "오늘arca5")
        self.assertNotEqual(fold("십일"),fold("11"))
        self.assertEqual(distance("abc", "aXcd"),2)
        self.assertEqual(distance("", "내일"),2)
        self.assertEqual(distance("가나", "가나"),0)

if __name__=="__main__":
    unittest.main()
