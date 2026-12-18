# Contributing to Arca

Start from a fresh clone of [heyarca/arca](https://github.com/heyarca/arca) and create a branch from `main`. If you have an older checkout, reapply your change on a new branch. The histories differ.

Read the [license guide](docs/LICENSING.md) and [contributor agreement](CLA.md) before submitting work. Each contributor signs once from their own GitHub account. The [signing guide](docs/cla-setup.md) explains how to sign and recheck a pull request.

## Development

Choose the component you want to work on. The [README](README.md#build-and-develop) covers setup.

| Component | Start here |
| --- | --- |
| Mac | [Desktop development and checks](apps/desktop/AGENTS.md) |
| iPhone and Apple Watch | [Build and test the Swift apps](apps/mobile/README.md) |
| Web and API | [Local setup and checks](apps/web/README.md) |
| Deep links | [Link site routes](apps/link-site/vercel.json) |
| Standalone services | [Runner](services/arca-runner/README.md), [call relay](services/call-relay/package.json), [transcription server](services/studio-stt/README.md) |

Run the relevant check from the **repository root**:

- Runner: `npm --prefix services/arca-runner test`
- CLA automation: `bun test ./.github/tests/cla.test.mjs`

Use synthetic examples when reporting bugs or adding fixtures. Remove credentials, private conversations, and personal data from logs and screenshots.

## Pull requests

- Give the change a concrete title, such as `fix(recordings): keep the transcript when notes generation fails`. Describe what someone could do before and what they can do now.
- Add a regression test for a bug when practical. Run the relevant checks and report the result, including anything you couldn't verify. For a visible change, show the affected screen with sample data.
- Keep unrelated changes separate. If a test needs to change, explain which behavior changed and why. Don't skip or weaken a failing check to get a passing result.

## Reviews

Explain the impact of a problem and how to reproduce it. Prioritize broken behavior, data loss, privacy, and missing coverage. Label optional suggestions clearly so contributors know what needs to change before merging.

Before merging, check the latest commit's `CLA` status. A successful workflow run alone does not confirm that everyone signed.
