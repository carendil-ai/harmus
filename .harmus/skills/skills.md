# Skills

## build-and-verify

When asked to change or fix Harmus:

1. Read `harmus.md` and the files involved.
2. Make the smallest change that fixes the issue.
3. Run `cd crates && cargo fmt --all` and `cargo clippy --all-targets -- -D warnings`.
4. Run `cd crates && cargo test` and `bun test`.
5. Report the commands and their results.

Use `--model mock/echo` for offline runs; never require a real API key.
