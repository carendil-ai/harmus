# Example: agents.md / skills.md

`AGENTS.md` and `SKILLS.md` load automatically (case-insensitive match)
alongside `harmus.md` — the core file carries project rules, these carry
role knowledge and reusable procedures.

---

# AGENTS.md (example)

## Reviewers

- `@ada` owns `src/domain/ledger` — loop her in on any double-entry changes
- security review is required for anything under `src/payments/`

## Working agreements

- one task per session; keep transcripts on topic
- when a task spans files, list the full change set before editing

---

# SKILLS.md (example)

## reproduce-a-flaky-test

1. `bun test:int --filter <name> --repeat 20`
2. capture the seed from the failing line, rerun with `--seed <seed>`
3. report flake rate in the PR description, then fix deterministically

## cut-a-patch-release

1. `bun run version:patch`
2. verify `CHANGELOG.md` updated; then `bun run build && bun test`
3. tag `v<version>` and push; CI publishes
