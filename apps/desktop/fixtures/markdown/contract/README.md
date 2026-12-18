# Desktop Markdown expectations

Each JSON record is keyed by a shared Markdown input ID. It records the visible Arca AST (without provenance fields), the compact preview, the search text, and any selected source-byte assertions. The test also checks that each visible text run has a source map. The unchanged Swift golden files remain a separate parser baseline, not the source of truth for desktop semantics.

- **kept Arca behavior:** the named case preserves the documented behavior. Examples include the Korean delimiter repair, literal math, legacy headings, nested tasks, and adjacent tables.
- **accepted difference:** the reason describes a visible or structural change, such as hiding resolved reference definitions or using spaces in compact multi-line titles.
- **Swift bug corrected:** the reason identifies a baseline defect that the desktop does not reproduce.

CI reads the shared inputs from `desktop/fixtures/markdown/inputs/`. When running only this package in a separate worktree before the fixture branch is integrated, set `ARCA_MARKDOWN_TEST_INPUTS` to a local copy of that directory. The test fails if a named input is missing or if a checked-in adversarial input differs from the evidence corpus. Long performance inputs and most intermediate streaming prefixes are outside this P1 subset.

Canonical highlights use separate tests. The local `arca-visible-text-v1` projection keeps visible runs, uses LF between blocks and table rows, and inserts tabs between table cells. It excludes list and task decorations. The server must confirm the complete key, projection version, and exact text before ranges can bind. The local projection alone does not establish compatibility with Harness.
