/**
 * `harmus context` / `harmus sessions` — context files and saved sessions.
 */

import { CoreBridge } from "../core-bridge.ts";
import { findCore } from "../binaries.ts";
import { readFileSync, existsSync } from "node:fs";
import { bold, dim, accent } from "../ansi.ts";

export async function cmdContext(args: string[]): Promise<number> {
	const cwd = args.includes("--cwd") ? args[args.indexOf("--cwd") + 1] : process.cwd();
	const bridge = new CoreBridge(findCore(), cwd);
	await bridge.start();
	const result = await bridge.request("context.load", { cwd });
	await bridge.shutdown();

	const files: Array<{ path: string; role: string }> = result.files ?? [];
	console.log(bold(`markdown context for ${cwd}`));
	if (files.length === 0) {
		console.log(dim("  (none — create harmus.md, or run `harmus init`)"));
		return 0;
	}
	for (const f of files) {
		console.log(`  ${accent(f.role.padEnd(14))} ${f.path}`);
	}
	if (args.includes("--render")) {
		for (const f of files) {
			console.log(`\n${dim(`── ${f.path} ──`)}`);
			if (existsSync(f.path)) console.log(readFileSync(f.path, "utf8"));
		}
	}
	return 0;
}

export async function cmdSessions(args: string[]): Promise<number> {
	const cwd = args.includes("--cwd") ? args[args.indexOf("--cwd") + 1] : process.cwd();
	const bridge = new CoreBridge(findCore(), cwd);
	await bridge.start();
	const result = await bridge.request("session.list", { cwd });
	await bridge.shutdown();

	const sessions: Array<{ id: string; model: string; createdAt: string; messages: number; preview: string; path: string }> =
		result.sessions ?? [];
	if (args[0] === "show" && args[1]) {
		const path = sessions.find((s) => s.id.startsWith(args[1]))?.path ?? args[1];
		if (!existsSync(path)) {
			console.error(`harmus sessions show: not found: ${path}`);
			return 1;
		}
		for (const line of readFileSync(path, "utf8").split("\n")) {
			if (!line.trim()) continue;
			try {
				const rec = JSON.parse(line);
				if (rec.type === "message") {
					for (const block of rec.content ?? []) {
						if (block.type === "text") console.log(`${rec.role === "user" ? "›" : "‹"} ${block.text}`);
						else if (block.type === "tool_use")
							console.log(dim(`  ● ${block.name} ${JSON.stringify(block.input).slice(0, 120)}`));
						else if (block.type === "tool_result")
							console.log(dim(`  ↳ ${String(block.content).split("\n")[0].slice(0, 140)}`));
					}
				}
			} catch {
				/* skip */
			}
		}
		return 0;
	}

	console.log(bold("saved sessions (.harmus/sessions)"));
	if (sessions.length === 0) {
		console.log(dim("  (none yet — sessions are created by harmus ask / harmus tui)"));
		return 0;
	}
	for (const s of sessions.slice(0, 30)) {
		console.log(`  ${s.id}  ${dim(s.model.padEnd(30))} ${String(s.messages).padStart(4)} msgs  ${dim(s.preview.slice(0, 60))}`);
	}
	console.log(dim(`\nreplay one:  harmus sessions show <id>`));
	return 0;
}
