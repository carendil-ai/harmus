/**
 * `harmus tui` — launch the OpenTUI-based interactive interface.
 */

import { spawn } from "node:child_process";
import { findCore, findTui, VERSION } from "../binaries.ts";
import { accent, dim, red } from "../ansi.ts";

export function cmdTui(args: string[]): number {
	const tui = findTui();
	if (!tui) {
		console.error(
			`${red("harmus:")} the OpenTUI interface binary \`harmus-tui\` was not found.\n` +
				`  install it:  curl -fsSL https://harmus.dev/install.sh | sh\n` +
				`  build it:    cargo build --release -p harmus-tui (requires the OpenTUI native library — see docs/architecture.md)\n` +
				`  meanwhile:   harmus ask "..."  works without the TUI`,
		);
		return 1;
	}
	const child = spawn(tui, args, { stdio: "inherit", cwd: process.cwd() });
	if (!process.env.HARMUS_QUIET) {
		console.error(dim(`launching Harmus TUI (core ${findCore()} …) v${VERSION}`));
	}
	child.on("error", (e) => {
		console.error(`harmus: failed to launch harmus-tui: ${e}`);
		process.exit(1);
	});
	child.on("exit", (code) => {
		process.exit(code ?? 0);
	});
	return 0;
}
