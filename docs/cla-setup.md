# Private release preparation

Keep both repositories private. No rename, publication, signature collection or
branch protection change is part of this branch.

## Repository names

1. Record repository IDs, default branch SHAs, origins, deployment hooks,
   release feeds, and Actions references for both repositories. Confirm that
   the organization can create the new name and that no legacy client depends
   on redirects from `heyarca/arca`. Reusing that name ends the old redirect.
2. After separate approval, rename the current `heyarca/arca` to
   `heyarca/arca-legacy` and update its clones, deployment hooks and CI first.
   Confirm its ID, default branch, and private visibility.
3. Rename `heyarca/arca-app` to `heyarca/arca`. Verify the original app repo
   ID, refs, PRs, release downloads and private visibility. Update all app
   remotes, the default release URL in `desktop/apps/electron/src/updates.ts`
   and its test. Do not point the updater at the old project before cutover.
4. If rollback is needed, restore the app name first, then the legacy name.
   Never replace a repository by pushing the other project's history over it.

Deletion commits preserve old files. Before any public switch, review reachable
history, branches, PRs, release assets, recordings and redistribution rights.
The current tip still includes prototype hardware and capture files.

## Contributor terms

The proposed check uses the Gaze contributor workflow (revision
`7e77db52172c67df0232435ed4fd0275e80aefdf`). Confirm redistribution rights
for that tooling before shipping. No Gaze signatures transfer. The scripts use
GitHub account IDs for the PR author and commit authors/co-authors, including
maintainers. GitHub bots are exempt. An unresolved author blocks the check.

1. Finalize the CLA and community license for Arca Intelligence, Inc. Obtain
   separate grants from existing contributors and identify third-party work.
   Confirm all changes to the agreement have a fresh version and ledger.
2. Check whether the private `cla-signatures` branch and `signatures/cla.json`
   already exist. Preserve any existing signatures. For a new ledger, run
   `node .github/scripts/cla/initialize.mjs signatures/cla.json` in a dedicated
   checkout of the storage branch, review and publish that branch first.
3. Run `bun test tests/cla.test.mjs`. Only after approval, rename the example to
   `.github/workflows/cla.yml` and update its test path. The first merge is not
   protected by the new workflow. The check runs trusted default-branch code,
   never PR code. It writes a status and a PR comment and records consent.
4. Test with a real consenting contributor, then require the CLA status on
   the protected branch. Preserve dated terms and evidence of assent. A GitHub
   comment does not establish employer authority or transfer existing rights.
