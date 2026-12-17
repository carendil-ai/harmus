# Example: harmus.md

This is what a real `harmus.md` looks like — the context file loaded into
every Harmus session for this project.

---

# harmus.md (example)

## Project

`payments-core` — card processing service. TypeScript, strict, Bun.

## Commands

- build: `bun run build`
- test: `bun test` (unit) · `bun test:int` (integration, needs docker)
- lint: `bun run lint -- --fix` (biome)

## Conventions

- two-space indent; no default exports; `type` imports with `verbatimModuleSyntax`
- money is integer cents, never floats; format at the edge
- errors: throw `AppError` subclasses only; nothing generic
- changes to `src/domain/**` require a test plan in the PR

## Landmines

- `src/legacy/` is frozen: do not "modernize" it; ask before touching
- integration tests are flaky on Mondays — rerun once before investigating
