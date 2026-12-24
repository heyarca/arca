# Licensing Arca

[Arca Community License 1.0](../LICENSE) is a source-available license from
Arca Intelligence, Inc. It permits individuals to use the covered software
for personal, noncommercial purposes. The license text controls.

| Use | Terms |
| --- | --- |
| Modify and run your own private copy | No publication required. |
| Give a modified copy to someone else or run it for others, even for free | Publish that version's corresponding source and provide a link as described in section 3. |
| Use Arca at work, resell it, provide paid hosting, or bundle it commercially | Obtain a separate written license from Arca Intelligence, Inc. before use. Publishing source is not a substitute. |

For commercial permission, contact Arca Intelligence, Inc. through the
[Arca organization](https://github.com/heyarca). A commercial agreement
should identify the licensee, products, permitted uses, distribution and
hosting rights, term, fees and any source obligations it replaces. No
commercial rights are granted merely by requesting a license.

## Contributions

The [CLA](../CLA.md) lets the Company license contributions under community
and commercial terms. Contributors retain copyright. It does not cover
unsubmitted forks or retroactively establish rights to earlier contributions.
Before distribution, maintainers must document the Company’s rights to
earlier contributions or exclude those portions. A commit by itself is not
a license grant. See the [signing procedure](cla-setup.md).

## Separate material

- The community license excludes hardware, firmware, branding, artwork,
  recordings, sample data and business documents. Do not assume permission
  to redistribute these materials.
- Dependencies and separately licensed components remain under their own
  terms. The [engine staging script](../apps/desktop/apps/electron/scripts/build-engine.sh)
  copies the upstream T3 license. Keep the [desktop font notices](../apps/desktop/apps/desktop/src/assets/fonts/)
  and [Watch font notices](../apps/mobile/ArcaVoiceWatch/Fonts/) with their assets.
- The desktop app removes speaker playback from the microphone with
  `sonora-fft` (BSD-3-Clause). Its [notice](../apps/desktop/apps/electron/resources/LICENSE-sonora)
  ships beside the daemon. Replace it when the pinned version changes.
- On supported Macs the desktop app transcribes with
  [cohere-metal](https://github.com/BradleyFarquharson/cohere-metal) (MIT) and
  downloads the Cohere Transcribe 2.0 Nano weights (Apache-2.0). The app ships
  both licenses and the [model notice](../apps/desktop/apps/speech-transcriber/cohere-transcribe-NOTICE).
  Update the notice when the pinned model revision changes.
- The standalone [CLA tooling](../.github/scripts/cla/NOTICE.md) retains
  AGPL-3.0-only. It is not part of the shipped app.
- The iPhone app transcribes on the device with the Cohere Transcribe 2.0 Nano
  weights (Apache-2.0), on a modified copy of
  [CohereMetal](../apps/mobile/Packages/ArcaVoiceKit/Vendor/README.md) (MIT). It
  tells voices apart with [FluidAudio](https://github.com/FluidInference/FluidAudio)
  (Apache-2.0) and NVIDIA's Nemotron 3 Diarization weights (OpenMDW-1.1). The
  repository and the app bundle don't contain any weights. The app downloads the
  speaker model by itself and Nano for whoever picks the free engine, and both
  stay under [their owners' terms](../apps/mobile/README.md#transcription-models-on-the-iphone).
