/**
 * `harmus doctor` — environment + self-test report from both layers.
 */

import { spawnSync } from "node:child_process";
import { VERSION, VENDOR, findBinary, findCore } from "../binaries.ts";
import { discoverPlugins } from "../plugins/loader.ts";
import { globalConfigPath, readJson } from "../settings.ts";
import { bold, dim, green, red, yellow } from "../ansi.ts";
import { CoreBridge } from "../core-bridge.ts";

export async function cmdDoctor(): Promise<number> {
	let failures = 0;
	const check = (label: string, ok: boolean, note = "") => {
		console.log(`  ${ok ? green("✓") : red("✗")} ${label.padEnd(13)} ${dim(note)}`);
		if (!ok) failures++;
	};

	console.log(bold(`Harmus doctor — v${VERSION} by ${VENDOR}`));

	// Bun
	const bun = spawnSync("bun", ["--version"], { encoding: "utf8" });
	check("bun", bun.status === 0, bun.status === 0 ? `v${bun.stdout.trim()}` : "missing — install: curl -fsSL https://bun.sh/install | bash");

	// Rust core
	const core = findBinary("harmus-core");
	check("harmus-core", !!core, core ?? "not found");

	// TUI
	const tui = findBinary("harmus-tui");
	check("harmus-tui", !!tui, tui ?? "not found (interactive TUI unavailable; harmus ask still works)");

	// Config + model
	const global = readJson(globalConfigPath());
	console.log(`  ${dim(`config: ${globalConfigPath()} ${global.model ? `(model: ${global.model})` : "(no model set)"}`)}`);

	if (core) {
		const bridge = new CoreBridge(core, process.cwd());
		await bridge.start();
		const init = await bridge.request("initialize", { cwd: process.cwd() });
		console.log(`  ${dim(`core: v${init.version} · agent dir ${init.agentDir} · protocol ${init.protocol}`)}`);
		const model = await bridge.request("model.resolve", {}).catch(() => null);
		check("model", !!model, model ? String(model.id) : "unresolved — run `harmus models` and set one");
		const cfg = await bridge.request("config.get", { cwd: process.cwd() });
		const locals = (cfg.providers ?? []).filter((p: any) => p.id === "ollama" || p.id === "local");
		const ctx = await bridge.request("context.load", { cwd: process.cwd() });
		console.log(`  ${dim(`context: ${(ctx.files ?? []).length} markdown file(s); project ${cfg.projectRoot}`)}`);
		for (const p of locals) {
			console.log(`  ${dim(`${p.id}: ${p.baseUrl}`)}`);
		}
		await bridge.shutdown();

		// Offline agent-loop self test through the mock provider.
		const probe = spawnSync(core, ["ask", "self test", "--model", "mock/tools", "--json", "--cwd", process.cwd()], {
			encoding: "utf8",
			timeout: 60_000,
		});
		const loopOk = probe.status === 0 && probe.stdout.includes("done");
		check("agent loop", loopOk, loopOk ? "tools + streaming verified offline" : probe.status === 0 ? probe.stdout.slice(0, 80) : "mock self-test failed");
	}

	// Plugins
	const plugins = await discoverPlugins(process.cwd());
	if (plugins.length) {
		console.log(`  ${green("✓")} plugins      ${dim(plugins.map((p) => p.plugin.name).join(", "))}`);
		for (const p of plugins) {
			if (!p.plugin.name) {
				console.log(`  ${yellow("!")} ${p.dir} has no name`);
			}
		}
	} else {
		console.log(`  ${dim("plugins: none installed")}`);
	}

	if (failures > 0) {
		console.log(`\n${red(`${failures} check(s) failed`)}`);
		return 1;
	}
	console.log(`\n${green("all checks passed")}`);
	return 0;
}
