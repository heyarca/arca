# Contributor signing

Read [CLA 1.0](../CLA.md) before signing. Every human pull request author,
commit author and co-author, including maintainers, signs once for this
repository. Link your commit email to your GitHub account. GitHub bot
accounts are exempt. Nobody can sign on another person's behalf.

When the check requests your signature, post this sentence as the entire
pull request comment from your own account:

> I have read the CLA Document and I hereby sign the CLA

Use a separate comment containing only `recheck` to refresh a result.
A recheck is not a signature. An unidentified author must first associate
their commit with a GitHub account.

## Maintainers

The [workflow](../.github/workflows/cla.yml) starts on the default branch.
It checks open, reopened, updated, edited and ready-for-review pull requests
and relevant issue comments. It loads only trusted default-branch scripts,
never contributor code. The initial pull request adding the workflow cannot
check itself. After merge, trigger a recheck on existing pull requests.

The workflow posts a `CLA` commit status and records signatures in
`signatures/cla.json` on the dedicated `cla-signatures` branch. It needs
contents, pull request and status write access. Preserve that ledger; do not
reinitialize it, reuse signatures from another repository or edit a person's
consent. Protect the ledger and require the `CLA` status on main when the
repository plan permits. Otherwise check the latest head's status manually
before merging. Do not treat a green workflow job alone as approval.

Install Bun 1.4 or later for the offline suite and run `bun test ./.github/tests/cla.test.mjs`
from the repository root. GitHub Actions runs the checker with Node.js. Validate the live
flow with a consenting author after merge. Before revising terms, preserve
the old signed version and ledger, use a new ledger and signing sentence,
and test that earlier comments cannot count as consent to the new version.
