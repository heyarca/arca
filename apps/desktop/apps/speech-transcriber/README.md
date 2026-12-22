# Local speech transcriber

The private Electron daemon uses this helper to transcribe saved recordings with [Cohere Transcribe 2.0 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) on Macs that can run it. Other Macs use the bundled Whisper tool. The model runs on the GPU through [cohere-metal](https://github.com/BradleyFarquharson/cohere-metal), pinned by revision. The helper reads the model folder and the audio file it is given. It never uses the network.

Build and stage with Xcode 26 or later on Apple Silicon:

```sh
node apps/desktop/apps/electron/scripts/stage-speech-transcriber.mjs /tmp/arca-speech-transcriber
```

The Electron `afterPack` hook runs the same step. It copies the helper, the licenses and `cohere-metal_CohereMetal.bundle`, which holds the GPU code and must stay beside the helper. SwiftPM also looks for that bundle in the folder the helper was built in, so on the Mac that built it a missing copy goes unnoticed. `--supported` and `qualify-mac.mjs` check for it.

Run the tests with `swift test`. They need no model.

## Calls

| Call | Result |
| --- | --- |
| `arca-speech-transcriber --supported` | exit code 0 if this Mac should use the model, 1 if not |
| `arca-speech-transcriber MODEL WAV` | `{"words":[{"text":" word","start":0.4,"end":0.9}]}`, in seconds |

A supported Mac has macOS 26 or later and an M3 or later. Every language in its language settings must be one the model knows: Arabic, Chinese, Dutch, English, French, German, Greek, Italian, Japanese, Korean, Polish, Portuguese, Spanish or Vietnamese. In any other language the model writes words nobody said and does not report a problem. The helper cannot tell which language a recording is in, so a meeting in another language still goes wrong on a supported Mac.

Together the words are the whole transcript. The engine gives no time to punctuation that stands alone or to a passage that is too fast for its timing head, so `TranscriberCore` places those between their neighbours. Japanese and Chinese have no spaces and can arrive as one long word, which is cut and timed again at each sentence. A recording that stays very quiet is raised before decoding, because the engine skips audio below -60 dBFS.

## What the daemon does

It picks one engine per recording. The first time, it downloads four files (486 MB) from a pinned Hugging Face revision, checks the size and SHA-256 of each, and gives the folder its name only after all of them pass. Whisper transcribes the recording if the download fails. It also takes over from the current part if the helper fails, takes longer than two minutes for a part of up to five minutes, or returns something unreadable. The daemon never deletes a Whisper model that is already installed.

Transcript rows end after each sentence, because the words carry no speaker. A row that spans two people cannot be labelled correctly later.
