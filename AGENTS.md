# Working on Arca

Start from `main` in [heyarca/arca](https://github.com/heyarca/arca). Older clones have different Git history. Port individual changes onto a fresh branch instead of merging old branches or pushing old refs.

## Choose the right workspace

There is no root install or build. Run commands in the app or service you are changing.

- **Mac:** [apps/desktop](apps/desktop/AGENTS.md) contains the Electron host, React UI, and Rust services. The Swift app is for iPhone and Apple Watch.
- **Mobile:** [apps/mobile](apps/mobile/AGENTS.md) uses XcodeGen and Swift packages.
- **Web:** [apps/web](apps/web/README.md) owns the Next.js routes, public assets, and database migrations. [apps/link-site](apps/link-site/vercel.json) deploys separately.
- **Services:** [services/](services/) has independent entry points. The [runner](services/arca-runner/src/engine.ts) imports the web app's [event validator](apps/web/lib/max/events.ts). Test both when changing the event format.

## Making changes

- Check the remote, working tree, and configured Git identity before committing. Use a separate worktree for substantial changes and preserve other work in progress.
- Regenerate lockfiles with the owning package manager. Keep dependency updates separate from unrelated edits.
- Keep user choices in the app's persisted settings. Use the existing configuration paths for deployment settings and credentials.
- Use synthetic data and isolated profiles. Keep credentials, local databases, personal recordings, and private conversations out of commits, logs, and screenshots. Use test services instead of real accounts for verification.
- Run the checks that exercise the behavior you changed. For shared formats, verify both the writer and the reader. Follow the [contribution guide](CONTRIBUTING.md) when opening a pull request.

## Maintaining these instructions

Keep shared constraints here and app-specific instructions next to the code. Link to scripts and manifests for commands and versions. Remove obsolete rules instead of recording individual incidents or temporary project status.
