/**
 * `harmus init` — scaffold `.harmus/`, harmus.md, and .harmusignore.
 */

import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { green, dim } from "../ansi.ts";

const HARMUS_MD = `# Harmus context

This is harmus.md — project instructions for Harmus (loaded into every session).

## Conventions

- Build command: bun run build (adjust to your repo)
- Test command: bun test
- Keep changes small and verifiable; run tests before finishing a task.

## Notes

- Add style guides, review checklists, and repository quirks here.
`;

const SETTINGS = `{
	"model": null,
	"confirmBash": false,
	"maxTurns": 48,
	"providers": {}
}
`;

const HARMUSIGNORE = `# .harmusignore — paths excluded from Harmus search tools (glob, grep, ls).
# Gitignore syntax. Applies in addition to .gitignore.
node_modules/
dist/
build/
target/
.env
`;

const SKILLS_MD = `# Skills

Describe reusable procedures for this repository, one section per skill.

## example-skill

When asked to <do X>: first read <file>, then <steps>.
`;

export function cmdInit(args: string[]): number {
	const cwd = args.includes("--cwd") ? args[args.indexOf("--cwd") + 1] : process.cwd();
	const dirs = [
		join(cwd, ".harmus"),
		join(cwd, ".harmus", "sessions"),
		join(cwd, ".harmus", "context"),
		join(cwd, ".harmus", "agents"),
		join(cwd, ".harmus", "skills"),
		join(cwd, ".harmus", "plugins"),
	];
	for (const d of dirs) mkdirSync(d, { recursive: true });

	const created: string[] = [];
	const ensure = (path: string, content: string) => {
		if (!existsSync(path)) {
			writeFileSync(path, content);
			created.push(path);
		}
	};
	ensure(join(cwd, "harmus.md"), HARMUS_MD);
	ensure(join(cwd, ".harmusignore"), HARMUSIGNORE);
	ensure(join(cwd, ".harmus", "settings.json"), SETTINGS);
	ensure(join(cwd, ".harmus", "skills", "skills.md"), SKILLS_MD);

	console.log(green("✓ Harmus project initialized"));
	console.log(dim("  created:"));
	for (const c of created) console.log(dim(`    ${c}`));
	console.log(dim(`  context: harmus.md, .harmus/**/*.md, AGENTS.md/SKILLS.md/... — all load automatically`));
	console.log(dim(`  next:    harmus models  (pick a model), then harmus tui`));
	return 0;
}
