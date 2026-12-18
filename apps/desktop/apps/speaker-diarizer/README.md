# Local speaker diarizer

The private Electron daemon uses this helper to work out who spoke in saved recordings. It uses the same [FluidAudio Community-1 diarizer](../../../mobile/Packages/ArcaVoiceKit/Sources/Diarize/MeetingSpeakers.swift) as the Swift Mac app. It loads only the compiled Core ML files shipped beside it. No speech, embeddings, transcript, or participant data goes to a service.

Build and stage with Xcode 26 or later on Apple Silicon:

```sh
node apps/desktop/apps/electron/scripts/stage-speaker-diarizer.mjs /tmp/arca-speaker-diarizer
```

The Electron `afterPack` hook runs the same step. The build pins SwiftPM and downloads only the model files and notices listed in `apps/desktop/apps/electron/scripts/speaker-models.json`. Model downloads happen at build time. The helper does not download or install anything on the customer's Mac. The models are Fluid Inference's modified Core ML conversions of the CC-BY-4.0 pyannote Community-1 components, with attribution to pyannote, WeSpeaker, BUT Speech@FIT, and Fluid Inference. Their upstream citations and license/provenance files ship under `speaker-diarizer/models`.

The daemon applies the greatest unambiguous voice overlap to each existing transcript line. It prefers microphone capture (with time offsets from system-only parts), accepts system-only capture or a mixed mono import, and leaves lines outside the selected track unchanged. It does not run Whisper again, rewrite notes, or infer the account owner's identity. Manual names and audio-based assignments are local annotations; they do not modify the recording, sync document, or participant records. Sync edits that replace a transcript line also replace its annotation anchor. If a rerun would assign one manual name to multiple voices or merge different manual identities, it preserves the existing state and asks the user to reset those names first.
