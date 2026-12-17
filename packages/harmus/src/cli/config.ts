/**
 * `harmus config` — show / get / set settings (merged view from the core).
 */

import { CoreBridge } from "../core-bridge.ts";
import { findCore } from "../binaries.ts";
import { globalConfigPath, projectSettingsPath, readJson, setDotted } from "../settings.ts";
import { bold, dim, green } from "../ansi.ts";

export async function cmdConfig(args: string[]): Promise<number> {
	if (args[0] === "set" && args.length >= 3) {
		const [, key, ...rest] = args;
		let value: unknown = rest.join(" ");
		if (value === "true") value = true;
		else if (value === "false") value = false;
		else if (value !== null && value !== "" && !isNaN(Number(value))) value = Number(value);
		const global = args.includes("--global");
		const path = global ? globalConfigPath() : projectSettingsPath(process.cwd());
		setDotted(path, key, value);
		console.log(green(`✓ ${key} = ${String(value)} (${path})`));
		return 0;
	}
	if (args[0] === "get" && args[1]) {
		const value = readJson(globalConfigPath())[args[1]] ?? readJson(projectSettingsPath(process.cwd()))[args[1]];
		console.log(value === undefined ? "(unset)" : typeof value === "object" ? JSON.stringify(value, null, 2) : String(value));
		return 0;
	}

	// show (default)
	const bridge = new CoreBridge(findCore(), process.cwd());
	await bridge.start();
	const result = await bridge.request("config.get", { cwd: process.cwd() });
	await bridge.shutdown();

	console.log(bold("Harmus configuration"));
	console.log(`  project root : ${result.projectRoot}`);
	console.log(`  model        : ${result.model ?? "(unset — auto-detected)"}`);
	console.log(`  provider     : ${result.defaultProvider ?? "(auto)"}`);
	console.log(`  confirmBash  : ${result.confirmBash}`);
	console.log(`  maxTurns     : ${result.maxTurns}`);
	console.log(`\n${bold("providers")}`);
	for (const p of result.providers ?? []) {
		const key = p.hasKey ? dim("● key set") : dim("○ no key");
		console.log(`  ${p.id.padEnd(12)} ${(p.kind as string).padEnd(10)} ${p.baseUrl}  ${key}`);
	}
	console.log(`\n${bold("files")}`);
	console.log(dim(`  ~/.harmus/config.json        global (create to persist settings)`));
	console.log(dim(`  .harmus/settings.json         project (overrides global)`));
	console.log(dim(`  env: HARMUS_MODEL, HARMUS_PROVIDER, HARMUS_MAX_TURNS, *_API_KEY`));
	console.log(dim(`\nset: harmus config set model anthropic/claude-sonnet-4-5-20250929`));
	return 0;
}
