# Arca desktop audio

`Recording` owns one capture on a Rust worker. Construct it with a
`MicrophoneSource`, optional `SystemAudioSource`, and `Clock`. The worker calls
`start`, polls regularly, and handles `pause`, `resume`, and `stop`. Those calls
can wait for the audio server, so keep them off an async runtime. Only the worker
writes files. `Snapshot` contains phase, elapsed time and whether system audio is
arriving, not audio. Keep the source traits, PCM packets, and file access in Rust;
publish only status through IPC.

The microphone is the recording. The phase becomes `Recording` when it sent
frames. Silent samples count; empty packets do not. When a microphone that was
heard sends nothing for two seconds, or a new one for five, `poll` reports a
timeout and leaves prior audio recoverable. `Snapshot.elapsed` counts written
PCM, not wall time, and does not rewind on a timeout. On callback overflow the
worker saves the queued prefix. An interrupted `poll` or `stop` can return a
source error with phase `Recovering`; the caller can resume into a new part or
call `stop` to save what remains. A capture without PCM returns an error and is
not published. Core Audio can hold a microphone back without a limit while it
opens. `Recording::opening` lets another thread give up on it: the recording then
writes nothing more, and its session can be recovered at once.

`Snapshot.microphone_silent` turns true after ten seconds of nothing but exact
zeros, which is what a muted headset or a closed MacBook delivers. A quiet room is
never exactly zero. It is only reported: the recording goes on, and the first other
sample, a pause or another microphone clears it.

System audio opens after the microphone on its own thread and joins when it
delivers. It is opened again when it fails, stalls or moves to another output.
Nothing about it delays, blocks or ends a recording, and a source that is stuck
in the system leaves only its thread behind. Its track begins with the first
sound, lined up with the microphone, and silence fills every gap, so both tracks
of a part share one timeline. `take_system_audio_issue` says why it is missing.
`Snapshot.system_audio` is false until it delivers. macOS hands silence to a tap
without permission, so it also turns false when a tap stays silent for 15 seconds
while another app plays.

## Recording parts

The part directories, filenames, and PCM format match Swift `RecordingParts`
and `ChannelWriter`: `microphone.caf` and `systemAudio.caf` in the recording
root, then in `part-1/`, `part-2/`, and so on. Each is mono, signed 16-bit
little-endian PCM at 16 kHz. Keeping the same layout means a future importer for
these Swift PCM recordings can register the files without re-encoding. Swift
session metadata, `mixed.caf`, and compacted M4A assets are outside this contract.

CAF data runs to EOF, so a process crash needs no container rewrite. Recovery
retains complete frames, trims a torn sample, and discards a partial header
that cannot contain PCM. A resumed or rebound capture writes new parts, leaving
prior audio unchanged. Both channels rotate together but are never mixed. A
microphone change seals the old part and tries the new microphone once. If
opening it fails, the worker may retry `resume` or finalize with `stop`. Opening a
crashed recording does not start either device.

Desktop finalization differs from Swift consolidation: it syncs retained PCM
and directories, writes and syncs a versioned marker, renames it to `finished`,
then syncs the recording directory again. Reopening checks the marker and PCM.
`RecordingArtifacts` lists playable files in numeric part order. The parts
remain authoritative, so stop does not duplicate audio or risk replaying a partly
completed merge. Recovery adds the longest channel in each sequential part;
per-track durations remain independent. Live, stopped, and recovered snapshots
use that same counting rule. Pauses and rebinds do not add time unless frames
were written. The caller supplies a trusted parent directory and enforces one
writer per recording. Recovery does not follow session, part, or track symlinks and
refuses multiply linked files.

Microphone maps to Me and system audio maps to Other. `label_utterance` accepts
an already matched utterance pair and prefers the direct system copy. Capture
stores both tracks as the devices delivered them. The helper test does not
verify deduplication at storage or display. P3b must use stable utterance
identity to save and emit one item for matched copies, including delayed updates
and replay, without dropping distinct concurrent speech.

## Playback in the microphone track

Without headphones, the microphone also records the other side of a call.
Local recognition therefore reads a copy of the microphone from which playback
matched to the system track of the same part has been subtracted
(`transcribe/echo.rs`). The files on disk never change. `RecordingPcm` has three
reads:

| Read | Used for | Samples |
| --- | --- | --- |
| `read` | uploads | as recorded |
| `read_for_recognition` | on-device speaker analysis | playback subtracted |
| `read_for_decoder` | on-device transcription | playback subtracted; where that removed at least half a second and speech stands well above the room, leftover room tone is muted and a microphone that is still very quiet is raised |

The filter is estimated again for every read, for delays between 1 and 384 ms,
and only from the waveforms. It needs a clear match in consecutive 30 ms frames.
Where it finds none, or without a system track, the samples stay as they were.
A reply spoken over the playback should survive, because only the part that
follows the system track is subtracted. A filter with a few distinct echoes is
used in the 640 ms block it was learned from. A dense one for late reflections
could match part of a quiet reply by chance, so it is used only if it also
predicts the next block better.

The unit tests use generated signals and the measurements in
[meeting-quality.md](../../docs/meeting-quality.md) use simulated rooms. Neither
shows how well this works with a particular speaker, microphone and room.

The FFT comes from [`sonora-fft` 0.3.0](https://docs.rs/crate/sonora-fft/0.3.0),
BSD-3-Clause, a port of WebRTC's copy of Takuya Ooura's FFT. The desktop app
ships its notice as `harnessd/LICENSE-sonora`.

## macOS binding spike

- [`cpal` 0.18.2](https://docs.rs/crate/cpal/0.18.2), Apache-2.0, provides
  microphone input. The adapter monitors the default input and reacts to stream
  invalidation without routing capture through IPC.
- [`objc2-core-audio` 0.3.2](https://docs.rs/crate/objc2-core-audio/0.3.2),
  Zlib, Apache-2.0, or MIT, exposes `AudioHardwareCreateProcessTap`,
  `CATapDescription`, and `AudioDeviceCreateIOProcIDWithBlock`. CPAL already
  uses the same bindings on macOS. The desktop adapter uses them directly to
  control the aggregate and follow the Swift implementation.
- [`cidre` 0.30.1](https://docs.rs/crate/cidre/0.30.1), MIT, also exposes the
  process tap and ships a Core Audio example. Its higher-level wrappers are
  useful, but would add a second family of Apple bindings to this crate.

`AudioHardwareCreateProcessTap` is available from macOS 14.2; Arca's platform
floor is macOS 15.0. The shipping Swift order is: create a private, unmuted
stereo-global tap without changing exclusivity; read the tap format; use a
physical output UID as the aggregate main subdevice; set tap drift compensation;
register a direct IOProc on a dispatch queue; start the device. Unlike Swift, the
aggregate does not set `kAudioAggregateDeviceTapAutoStartKey`. With it, a quiet
Mac delivered no frames, and every microphone start on the Mac, in any process,
waited until something played (measured on macOS 26.2). Teardown stops the
device, destroys the IOProc, destroys the aggregate, then destroys the tap. This
adapter also requires an output-only clock anchor, using built-in output if
necessary. It rejects extra input buffers rather than risk recording a duplex
device's microphone as system audio.

The focused Rust tests use only synthetic PCM. P3a needs a Developer ID signed,
notarized, and stapled build verified on a second Mac. On that build, check
fresh microphone and system-audio consent prompts with
`NSMicrophoneUsageDescription` and `NSAudioCaptureUsageDescription`, denial and
later grant, an actual meeting app's system audio, route changes with headphones
and duplex hardware, sleep and wake, long capture, and teardown. Also verify
that recording, recovery, and playback work with networking unavailable.
Successful compilation does not prove any of those runtime behaviors.
