# Contributor signing

Read [CLA 1.0](../CLA.md) before signing. Every human pull request author,
commit author and co-author, including maintainers, signs once for this
repository. Link your commit email to your GitHub account. Nobody can sign
on another person's behalf.

When the check requests your signature, post this sentence as the entire
pull request comment from your own account:

> I have read the CLA Document and I hereby sign the CLA

Use a separate comment containing only `recheck` to refresh a result.
A recheck is not a signature. An unidentified author must first associate
their commit with a GitHub account.

GitHub Actions records new signatures in [signatures/cla.json](../signatures/cla.json)
on `main`. The bot commit names the signer and links to the pull request.
The ledger preserves the original comment, time, account ID and repository ID.
Changing your GitHub login does not require another signature.

## Maintainers

The [workflow](../.github/workflows/cla.yml) runs the same [checker](../.github/scripts/cla/check.mjs)
for PR updates, signature comments and rechecks. Only trusted default-branch
code runs. GitHub Actions, Dependabot and GitHub's web-flow account are
recognized by account ID. No maintainer is exempt.

Require the `CLA` commit status on the latest PR head when the repository
plan permits. Otherwise check it manually. A successful workflow job means
the check ran, not that everyone signed. A missing signature fails the
status. If the workflow cannot resolve the PR head, the job fails without
publishing a new status. The previous status may still be visible. Once
the check starts, it tries to report an error status if it fails. Check
the run log and recheck if the latest run failed or the status is missing.

To recheck an open PR, choose **Actions → CLA → Run workflow** on `main`
and enter its number. A recheck can recover an existing signing comment.
It does not sign for anyone or create a commit for an existing signature.

The workflow uses its built-in token to update the ledger and PR comments
and publish statuses. Branch rules must allow bot updates to the ledger.
If a write fails, check the workflow log and branch rules before retrying.
Do not edit the ledger in a PR, copy signatures from another repository,
or replace a missing file with an empty ledger. Recover it from verified
history. The old `cla-signatures` branch is no longer read or updated.

Install Bun 1.4 or later for the offline suite and run `bun test ./.github/tests/cla.test.mjs`
from the repository root. GitHub Actions runs the checker with Node.js. Validate the live
flow with a consenting author after merge. Before revising terms, preserve
the old signed version and ledger, use a new ledger and signing sentence,
and test that earlier comments cannot count as consent to the new version.
