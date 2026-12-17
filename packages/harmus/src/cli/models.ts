/**
 * `harmus models` — list, filter, and set the model (API and local).
 */

import { CoreBridge } from "../core-bridge.ts";
import { findCore } from "../binaries.ts";
import { CATALOG, PROVIDER_LABELS, contextLabel } from "../models.ts";
import { bold, dim, green, accent } from "../ansi.ts";
import { globalConfigPath, projectSettingsPath, readJson, setDotted } from "../settings.ts";

interface CoreModel {
	id: string;
	provider: string;
	model: string;
	name: string;
	kind: "api" | "local";
	context?: number;
}

export async function cmdModels(args: string[]): Promise<number> {
	let provider: string | undefined;
	let query: string | undefined;
	for (let i = 0; i < args.length; i++) {
		if (args[i] === "--provider" || args[i] === "-p") provider = args[++i];
		else if (args[i] === "--set") {
			return setModel(args[++i], false);
		} else if (args[i] === "--set-global") {
			return setModel(args[++i], true);
		} else if (!args[i].startsWith("-")) {
			query = args[i];
		}
	}

	const bridge = new CoreBridge(findCore(), process.cwd());
	await bridge.start();
	const result = await bridge.request("models.list", { provider, query });
	await bridge.shutdown();

	const models: CoreModel[] = result.models ?? [];
	const catalog = new Map(CATALOG.map((c) => [c.id, c]));
	const current = readJson(projectSettingsPath(process.cwd())).model ?? readJson(globalConfigPath()).model;

	if (models.length === 0) {
		console.log(
			`no models found${provider ? ` for provider ${provider}` : ""} — check API keys, or run a local runtime (ollama serve, LM Studio).`,
		);
		return 0;
	}

	// Group by provider.
	const byProvider = new Map<string, CoreModel[]>();
	for (const m of models) {
		const list = byProvider.get(m.provider) ?? [];
		list.push(m);
		byProvider.set(m.provider, list);
	}

	console.log(bold(`Harmus models — API and local`) + dim(`  (current: ${current ?? "unset"})`));
	for (const [prov, list] of byProvider) {
		console.log(`\n${accent(PROVIDER_LABELS[prov] ?? prov)}${dim(` — ${prov}`)}`);
		for (const m of list.slice(0, 25)) {
			const nice = catalog.get(m.id)?.name ?? m.name;
			const ctx = m.context ? dim(` ${contextLabel(m.context)} ctx`) : "";
			const mark = m.id === current ? green(" ●") : "";
			console.log(`  ${m.id.padEnd(52)} ${nice}${ctx}${mark}`);
		}
		if (list.length > 25) console.log(dim(`  … ${list.length - 25} more`));
	}
	console.log(dim(`\nset one:  harmus models --set <id>        (project .harmus/settings.json)`));
	console.log(dim(`global:   harmus models --set-global <id> (~/.harmus/config.json)`));
	console.log(dim(`use one:  harmus ask "..." --model <id>`));
	return 0;
}

async function setModel(id: string | undefined, global: boolean): Promise<number> {
	if (!id) {
		console.error("harmus models --set <provider/model>");
		return 2;
	}
	const path = global ? globalConfigPath() : projectSettingsPath(process.cwd());
	setDotted(path, "model", id);
	console.log(green(`✓ model set to ${id} (${global ? "~/.harmus/config.json" : ".harmus/settings.json"})`));
	return 0;
}

export async function cmdModelsLocal(): Promise<number> {
	const bridge = new CoreBridge(findCore(), process.cwd());
	await bridge.start();
	const result = await bridge.request("models.list", { provider: "ollama" });
	const local: CoreModel[] = ((result.models ?? []) as CoreModel[]).filter((m: CoreModel) => m.kind === "local");
	const lm = await bridge.request("models.list", { provider: "local" });
	const lmstudio: CoreModel[] = ((lm.models ?? []) as CoreModel[]).filter((m: CoreModel) => m.kind === "local");
	await bridge.shutdown();
	console.log(bold("local models"));
	for (const m of [...local, ...lmstudio]) console.log(`  ${m.id}`);
	if (local.length + lmstudio.length === 0) {
		console.log("  (none detected — is `ollama serve` or LM Studio running?)");
	}
	return 0;
}
