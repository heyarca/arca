# Local speaker diarizer

The private Electron daemon uses this helper to work out who spoke, both in saved recordings and while a recording is open. Saved recordings use NVIDIA's Nemotron 3 Diarization on the Neural Engine, with eight model slots. Silence returns an empty result. If assets are missing or damaged, inference fails, or its result is untrustworthy, the helper uses the FluidAudio Community-1 pass. It rejects non-finite predictions and audible recordings with no accepted voices or all eight slots occupied. It loads only the compiled Core ML files shipped beside it. No speech, embeddings, transcript, or participant data goes to a service.

Build and stage with Xcode 26 or later on Apple Silicon:

```sh
node apps/desktop/apps/electron/scripts/stage-speaker-diarizer.mjs /tmp/arca-speaker-diarizer
```

The Electron `afterPack` hook runs the same step. The build pins SwiftPM and downloads only the model files and notices listed in `apps/desktop/apps/electron/scripts/speaker-models.json`. Model downloads happen at build time. The helper does not download or install anything on the customer's Mac. The Nemotron conversion, its OpenMDW 1.1 license, and the upstream attribution and conversion notices ship under `speaker-diarizer/models/nemotron`. The Community-1 models are Fluid Inference's modified Core ML conversions of the CC-BY-4.0 pyannote Community-1 components, with attribution to pyannote, WeSpeaker, BUT Speech@FIT, and Fluid Inference. Their upstream citations and license/provenance files ship under `speaker-diarizer/models`.

Run the tests with `swift test`. They use small made-up vectors and need no models.

## Calls

| Call | Input | Output |
| --- | --- | --- |
| `arca-speaker-diarizer MODELS WAV` | audio only | `[{voice, startMs, endMs}]` from the diarizer alone |
| `arca-speaker-diarizer MODELS WAV --turns` | the start and end of each transcript line, in ms, on stdin | the same shape, with line refinement on the Community-1 fallback |
| `arca-speaker-diarizer MODELS --live` | one JSON request per line with up to 120 seconds of PCM and 40 lines | one JSON array of voice IDs per request, `null` where unsure |

The daemon sends times, never transcript text or names. For the Community-1 fallback, `--turns` can also mark pairs of neighbouring lines that are clearly two people, for example a request and its answer, and say that the audio is a system track. `SpeakerTurns` then compares a voice embedding of each line with the others. It can move a line to another voice, split a voice that covers two people, or leave a line unlabelled. It has no model of its own.

In `--live` mode the helper uses Community-1 voice embeddings and keeps up to 32 voice centers per track in memory, so a number can return after a pause. They are gone when the recording ends.

## What the daemon does with the result

A pass runs once after the first transcription, for recordings on this Mac and mono imports. Microphone and system audio are analysed separately, with speaker playback removed from a copy of the microphone, and get separate voice numbers. A line gets a voice only when that voice covers enough of it and no other voice comes close. The first notes wait 10 to 120 seconds for the pass, depending on the recording length. If it takes longer, the labels arrive later and the notes are not written again. If the helper is missing or fails, the transcript keeps its track labels. While a pass runs, the recording cannot be summarized again, because the numbers may still change.

The helper reads a temporary copy of the audio in the recording's folder. The copy is deleted when the pass ends, or at the next start if the app was stopped before that.

Numbers shown during the recording are kept when the saved result agrees with them. A late result never replaces a name someone typed or a transcript that changed in the meantime.

People can name a voice, separate the voices again, or correct a single line. If a new pass would give one typed name to two voices or merge two named voices, the daemon keeps the old result and asks the user to reset those names first. Names, assignments and corrections are stored next to the recording and never change the audio or the transcript. Synced copies carry the voice names and numbers. A correction to a single line stays on this Mac. The model that writes the notes receives voice numbers, including corrected ones, and never the names people gave to a voice or a line. If sync replaces a transcript line, its assignment goes with it.

These labels are estimates. See [meeting-quality.md](../../docs/meeting-quality.md) for what was measured and what was not.
