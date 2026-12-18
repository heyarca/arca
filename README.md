![Arca](.github/assets/cover.jpg)

<p align="center">
  <a href="https://github.com/heyarca/arca-releases/releases/download/mac-beta-20261206/Arca-beta.dmg"><img src=".github/assets/download-mac.png" width="181" height="36" alt="Download Arca for Mac (beta DMG)"></a>
  <a href="https://github.com/heyarca/arca-releases/releases/tag/mac-beta-20261206"><img src=".github/assets/macos.png" width="210" height="36" alt="macOS 15 or later on Apple silicon. Release notes and checksum"></a>
  <a href="LICENSE"><img src=".github/assets/license.png" width="168" height="36" alt="Arca Community License"></a>
</p>

The [Mac beta](https://github.com/heyarca/arca-releases/releases/tag/mac-beta-20261206) is signed and notarized.
Agent Sessions is available in the [source build](#desktop) and is not included in this beta.

## Pick up a conversation where another agent left off

You planned a beta in Claude Code and worked out the announcement in Codex.
Search for `launch` in Arca, find the decision, and quote it in your next
chat without copying the entire conversation.

[Watch the demo (MP4)](docs/demo/agent-sessions.mp4) · [View the draft](docs/demo/draft.png)

![Arca workspace on macOS with chat, memory, and tracked requests](docs/demo/workspace.png)

Arca is a local-first Mac app for conversations, meeting notes, and delegated
work. The desktop app uses Electron, React, Rust, and a bundled T3 engine.
Companion apps run on iPhone and Apple Watch.

## Try Agent Sessions

In a packaged Mac build with private chat, type **`/agent-sessions`** in
the composer and select **Agent Sessions**.

1. Choose where to search. All sources start off. Arca saves your choices
   for the current desktop profile on this Mac.
2. Search for a phrase like `launch`. Review matching messages from
   Arca, Claude Code, Codex, Prime Agent, or Pickle via OpenPickle's cached
   primary conversation.
3. Choose **Insert excerpt**. Arca adds a quoted reference to your existing
   draft. Review it and send it to the provider you choose.

![Agent Sessions showing local matches from Pickle, Prime, Codex and Claude](docs/demo/agent-sessions.png)

The screenshots and recording use synthetic conversations in a local Mac build.
No messages were sent.

The reader ships with Arca. No Python environment, separate skill install,
or provider configuration changes are needed. **Check for updates** checks
for an Arca app release, including reader improvements.

Search runs locally. External histories come from the current Mac user's
standard transcript folders and may span projects. The reader searches recent
files and the end of large logs, so older messages can be missing. It reads
user and assistant text, skipping separate tool and reasoning records. Pickle
requires an existing OpenPickle cache. Arca searches its own private chat
history, not the separate T3 desktop database. There is no automatic
cross-provider sync. Sending a draft shares its contents with the selected
provider, which may run remotely and charge for usage.

## From conversation to follow-up

- **Memory** connects people, decisions, projects, and promises to their sources.
  Open the source when you need to check what someone said.
- **Chat** tracks requests separately from the conversation. A model checks
  the response and available work for missing steps. Review the evidence
  before relying on an external outcome.
- **Agent Skills** (`/agent-skills`) previews project skills in
  `.agents/skills` and links selected ones into `.claude/skills`. Existing
  files stay in place. This is separate from searching conversations.
- **Recordings** live in the Library. Talk uses local speech recognition;
  response generation can use a remote model.

## Build and develop

Start in the directory for the part of Arca you want to change. Each app
has its own build tools and dependencies.

| Directory | What lives there |
| --- | --- |
| [apps/desktop](apps/desktop/) | Mac app, Electron host, React UI, and Rust services |
| [apps/mobile](apps/mobile/) | iPhone, Apple Watch, widgets, and App Clip |
| [apps/web](apps/web/) | Next.js pages, API routes, and database migrations |
| [apps/link-site](apps/link-site/) | Deep links and contact cards |
| [services](services/) | Runner, call relay, and transcription server |
| [docs](docs/) | [Architecture](docs/architecture/), [design](docs/design/DESIGN.md), [specs](docs/specs/), and [demos](docs/demo/) |

### Desktop

Use the versions in [package.json](apps/desktop/package.json),
[.node-version](apps/desktop/.node-version), and
[rust-toolchain.toml](apps/desktop/rust-toolchain.toml).

```sh
cd apps/desktop
pnpm install --frozen-lockfile
pnpm --filter @arca/desktop test
pnpm --filter @arca/electron test
```

For development, configure an isolated [Harness daemon](apps/desktop/crates/arca-harnessd/README.md)
and run `pnpm --filter @arca/electron dev`. Development uses the configured
daemon. It does not start the packaged private chat or expose its session
reader. For a packaged Apple Silicon build, see the
[desktop prerequisites](apps/desktop/AGENTS.md) and
[release script](apps/desktop/apps/electron/scripts/release-mac.sh).
The retained Tauri host is frozen.

### iPhone and Apple Watch

With Xcode and XcodeGen installed:

```sh
cd apps/mobile
xcodegen generate
xcodebuild -project ARCA.xcodeproj -scheme ARCA \
  -destination "generic/platform=iOS" build CODE_SIGNING_ALLOWED=NO
```

See the [mobile guide](apps/mobile/README.md) for distribution settings.
The native app targets are iOS and watchOS. The Swift Mac app is in Git history.

### Web and API

```sh
cd apps/web
npm ci
npm run dev
```

Open [the local demo](http://localhost:4174/arcademo). Demo transcription
works without provider keys. See the [web guide](apps/web/README.md) for
configuration, existing local data, and deployment paths.

## Contributing and verification

Open [issues](https://github.com/heyarca/arca/issues/new) and
[pull requests](https://github.com/heyarca/arca/compare) in **heyarca/arca**.
Start from a fresh clone. Earlier history was filtered to remove internal
material and recordings. Prior commit IDs and discussions belong to the
previous private repositories. Do not push branches from those checkouts.
Port pending changes as reviewed patches rather than merging the old history.

Read the [contribution guide](CONTRIBUTING.md) and [agent instructions](AGENTS.md)
for testing, review, and contributor signing.

## Licensing

Arca Intelligence, Inc. offers the [Arca Community License](LICENSE) for
personal, noncommercial use. Private changes may stay private. If you
distribute a modified version or offer it to others as a service, publish
its corresponding source. Commercial use requires a separate written license
from Arca Intelligence, Inc. See [licensing and exclusions](docs/LICENSING.md)
and the [contributor agreement](CLA.md).
