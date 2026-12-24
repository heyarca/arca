# Measuring transcripts and speaker numbers

How to measure two parts of the Mac meeting recorder on public recordings: the text of a transcript, and the speaker number on each of its lines. The results so far are below, after what they do not show.

## What these results do not show

- **No real room was recorded.** Every recording with separate microphone and system tracks is a mix made on a computer from clips of people reading aloud. The sound of a loudspeaker was imitated with delays, reflections and noise. No loudspeaker, microphone or free conversation was involved.
- **There is no untouched test set.** The code was adjusted while looking at results from all of these recordings. Expect new recordings to do worse.
- **The notes are not measured.** Whether a summary, decision, task, owner or date is right needs a person to judge.
- **The figures cannot be compared with those of other products.** Speaker numbers are counted per transcript line. This is not the diarization error rate (DER) that papers report.

## Measure it yourself

You need an Apple Silicon Mac with Xcode 26 or later, CMake, Node 26, Rust and Python 3.9 or later. Run everything in `apps/desktop`.

Build the daemon and the two local engines:

```sh
cargo build --release --locked -p arca-harnessd
sh apps/electron/scripts/build-whisper.sh
rm -rf /tmp/arca-engines && mkdir /tmp/arca-engines
cp -R apps/electron/resources/whisper /tmp/arca-engines/
node apps/electron/scripts/stage-speaker-diarizer.mjs /tmp/arca-engines/speaker-diarizer
```

The speech model is `ggml-large-v3-turbo-q5_0.bin`. Its address is in `crates/arca-harnessd/src/desktop_chat/meetings/inference.rs`. The replay script refuses any other file.

The folder above does not contain the helper for Cohere Nano, so the replay measures Whisper on every Mac. The results below are Whisper's too.

Then turn the recordings into transcripts. They must be mono WAV files with 16 kHz, 16 bits and at most 128 MiB:

```sh
# Separate tracks: NAME-mic.wav next to NAME-system.wav
python3 scripts/meeting_replay.py --paired --daemon target/release/arca-harnessd \
  --bundle /tmp/arca-engines --model MODEL.bin --out results recordings/*-mic.wav

# One track, compared with the speaker helper of an older build
python3 scripts/meeting_replay.py --baseline OLD/arca-speaker-diarizer \
  --daemon target/release/arca-harnessd --bundle /tmp/arca-engines \
  --model MODEL.bin --out results recordings/*.wav
```

Each recording gets its own temporary profile with automatic notes switched off. The script never opens an existing profile and never replaces an earlier result.

Finally, compare the results with what was really said:

```sh
python3 scripts/meeting_quality.py --channels REFERENCES results/*.result.json   # separate tracks
python3 scripts/meeting_quality.py results/*.result.json                         # one track
python3 scripts/meeting_quality.py --partial results/*.result.json               # only part of the speech is labelled
python3 scripts/meeting_quality.py --ami ami_public_manual_1.6.2.zip results/*.result.json
```

A reference is a file `NAME.json` with one entry per turn, such as `{"startMs": 0, "endMs": 1800, "who": "A", "text": "...", "channel": "mic"}`. `channel` is `mic` or `system` and only needed for separate tracks. Without `--channels`, the file belongs next to the result.

| Field | Meaning |
| --- | --- |
| `edits` | How many characters have to be added, removed or replaced to turn the transcript into the reference. Spaces, punctuation and capitals do not count. |
| `unaligned` | Turns with less than half of their characters found in the transcript. |
| `uncovered` | Turns with a transcript line during less than half of their time. |
| `unmatched` | Transcript lines that mostly fall outside the turns, or across two people. |
| `startMs`, `endMs` | Distance between the start or end of a turn and of the line that contains it. |
| `correct`, `wrong`, `unknown` | Lines with the number of the person who speaks most of the line, with another number, or without one. Each number can stand for one person per recording. |
| `excluded` | Lines where nobody has at least 60% of the labelled time. With `--partial`, also lines with less than half of their time labelled. |
| `candidate`, `baseline` | The numbers of this build, and what the older helper would have given the same lines. |

Run the tests of both scripts with `python3 -m unittest discover -s scripts -p 'test_*.py'`.

## Results

Measured on 22 December 2026 on one Apple Silicon Mac, one run per recording.

The figures come from development builds. On 23 December, one recording from each of the 13 rows in the two tables about separate tracks was replayed with the committed transcription and speaker code. Text, times and speaker numbers were identical. The committed helper also found the same voices in one AMI recording and five Korean clips. The other recordings were not repeated.

### Loudspeaker sound in the microphone track

Without headphones, the microphone also hears the other side of a call. The table counts `edits` in the microphone track. "Before" is a development build without the step that removes this sound.

| Mix | Recordings | Characters | Before | After |
| --- | ---: | ---: | ---: | ---: |
| A, no loudspeaker | 6 | 793 | 21 | 21 |
| A, delayed copy | 6 | 793 | 1060 | 14 |
| A, room reflections | 6 | 793 | 1043 | 25 |
| B, no loudspeaker | 4 | 459 | 41 | 41 |
| B, quiet person and louder copy | 4 | 459 | 779 | 36 |
| B, desk reflections | 4 | 459 | 776 | 46 |
| B, long reverberation | 4 | 459 | 780 | 38 |

Before, the transcript contained the other side a second time, which is why there are more edits than characters. In the 24 recordings with loudspeaker sound, `unmatched` lines fell from 131 to 3. The system track stayed the same, with 25 edits in 1062 characters (A) and 17 in 747 (B).

### A quiet second person at the same microphone

"Before" is an earlier development build that nobody received. It already removed loudspeaker sound.

| Mix | Characters | Edits before | Edits after | `unaligned` before | `unaligned` after |
| --- | ---: | ---: | ---: | ---: | ---: |
| Zeroth, equally loud, with loudspeaker | 1177 | 73 | 49 | 0 of 36 | 0 of 36 |
| Zeroth, second person quiet | 1177 | 379 | 145 | 8 of 36 | 1 of 36 |
| Zeroth, second person quiet, with loudspeaker | 1177 | 538 | 166 | 15 of 36 | 4 of 36 |
| FLEURS, equally loud | 1772 | 134 | 134 | 2 of 49 | 2 of 49 |
| FLEURS, second person quiet | 1772 | 501 | 227 | 12 of 49 | 3 of 49 |
| FLEURS, second person quiet, with loudspeaker | 1772 | 424 | 243 | 11 of 49 | 2 of 49 |

The quiet person is 34 to 39 dB below the other one in the Zeroth mixes and 30 to 39 dB in the FLEURS mixes. That is still much harder than two equally loud people. In the last row, `unmatched` lines rose from 5 to 8.

### Times

A line can start many seconds too early when a long silence comes before the speech, because the decoder counts the silence as part of the line. In the last FLEURS mix, 7 of the 47 aligned microphone turns start 6 to 17 seconds early. In the system track, which no processing touches, 4 of 27 start 12 to 30 seconds early. For all other turns, note that the reference times are the edges of the clips. They include up to about 1.5 seconds of silence in Zeroth and 2.5 seconds in FLEURS.

### Speaker numbers

The same transcript lines with the speaker helper from before this work and with the new one:

| Recordings | Lines | Correct | Wrong | No number | Excluded |
| --- | ---: | ---: | ---: | ---: | ---: |
| AMI, 16 English meetings, 9.1 hours | 5667 | 5269 → 5442 | 235 → 101 | 163 → 124 | 1388 |
| GigaSpeechBench, 48 Korean clips, 5.2 hours | 3282 | 3007 → 3045 | 244 → 160 | 31 → 77 | 1566 |
| GigaSpeechBench, 32 more Korean clips, 1.5 hours | 520 | 466 → 500 | 54 → 17 | 0 → 3 | 424 |
| Zeroth, 27 mixes of people reading, 1.2 hours | 464 | 462 → 461 | 2 → 1 | 0 → 2 | 1 |

- The AMI audio is the mix of the headsets everybody wore. A single microphone on a table is harder.
- Many lines are excluded, 20% in AMI and 34% in the Korean clips. They are often the difficult ones, with short or overlapping speech.
- In the Korean clips, part of the gain is that the new helper more often gives no number instead of a wrong one.
- The first line after a change of speaker is the weakest: 800 of 881 are correct in AMI (697 before), and 153 of 215 in the 48 Korean clips (141 before).

The transcripts of the 27 reading mixes have 935 edits in 19,288 characters.

## Recordings used

| Set | Version | Part | Licence |
| --- | --- | --- | --- |
| [Zeroth-Korean](https://www.openslr.org/40/), from `kresnik/zeroth_korean` | `1fe937899f828af822293d05e086200946088bdf` | test, 457 clips of 10 readers | CC BY 4.0 |
| [FLEURS](https://huggingface.co/datasets/google/fleurs) | not recorded | Korean, dev | CC BY 4.0 |
| [GigaSpeechBench](https://huggingface.co/datasets/speechcolab/GigaSpeechBench) | `55ce5222f21f314759f5bfe8212eff34cd730aa2` | Korean, test, clips with 2 to 12 speakers | CC BY 4.0 |
| [AMI Meeting Corpus](https://groups.inf.ed.ac.uk/ami/corpus/), audio from `FluidInference/ami-corpus-mirror` | `722d8891643e1e4dc62cfd0d198fa05a1646c3cc` | `sdm/*.Mix-Headset.wav` of EN2002, ES2004, IS1009 and TS3003, a to d | CC BY 4.0 |

The recordings, references and results are not in this repository. Neither are the scripts that made the mixes, so the tables about separate tracks can be repeated with similar mixes but not exactly.

The mixes put clips in a random order, 0.12 to 0.55 seconds apart (0.2 in FLEURS). The Zeroth ones have two to four readers. FLEURS does not say who reads. Some turns start up to 2.7 seconds before the turn on the other track ends. Set A has 6 conversations with 58 Zeroth clips, set B has 4 with 35 others, the quiet-person set has 6 with 66 others, and the FLEURS set has 8 with 76 clips. The 27 mixes in the table about speaker numbers use all 457 Zeroth clips, so they share voices and clips with the other Zeroth sets. The imitated loudspeaker sound is the system track, delayed by 12 to 207 ms and at 12 to 33% of its level, in most mixes with a few fixed reflections. Most mixes also have weak noise.
