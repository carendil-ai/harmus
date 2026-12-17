/**
 * `harmus plugins` — list, create (scaffold), and run plugin commands.
 */

import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { discoverPlugins } from "../plugins/loader.ts";
import { activate } from "../plugins/runtime.ts";
import { bold, dim, green, accent } from "../ansi.ts";
import { projectRoot } from "../settings.ts";

const PLUGIN_TEMPLATE = `import { definePlugin, defineTool, defineCommand } from "@carendil-ai/harmus-plugin-sdk";

/**
 * __NAME__ — a Harmus plugin.
 * Tools are callable by the model; commands run by you via
 * \`harmus plugins run __CMD__ -- …\`.
 */

const __TOOL__ = defineTool({
\tname: "__TOOL__",
\tdescription: "Describe what this tool does for the model.",
\tinputSchema: {
\t\ttype: "object",
\t\tproperties: {
\t\t\tinput: { type: "string", description: "The input to transform" },
\t\t},
\t\trequired: ["input"],
\t},
\tasync execute(input) {
\t\treturn { output: JSON.stringify(input) };
\t},
});

export default definePlugin({
\tname: "__NAME__",
\tversion: "0.1.0",
\tdescription: "TODO: what this plugin adds to Harmus.",
\ttools: [__TOOL__],
\tcommands: [
\t\tdefineCommand({
\t\t\tname: "__CMD__",
\t\t\tdescription: "TODO: what this command does.",
\t\t\trun: async (argv, ctx) => {
\t\t\t\tctx.stdout("argv: " + argv.join(" "));
\t\t\t\treturn 0;
\t\t\t},
\t\t}),
\t],
});
`;

const PLUGIN_PKG = (name: string) => `{
\t"name": "${name}",
\t"version": "0.1.0",
\t"type": "module",
\t"main": "index.ts",
\t"keywords": ["harmus-plugin"],
\t"dependencies": {
\t\t"@carendil-ai/harmus-plugin-sdk": "workspace:1.0.0"
\t}
}
`;

export async function cmdPlugins(args: string[]): Promise<number> {
	const cwd = process.cwd();
	const root = projectRoot(cwd);

	if (args[0] === "create" && args[1]) {
		return createPlugin(args[1], join(cwd, ".harmus", "plugins"));
	}
	if (args[0] === "run") {
		return runPluginCommand(args.slice(1), cwd, root);
	}

	// default: list
	const loaded = await discoverPlugins(cwd);
	console.log(bold("Harmus plugins"));
	if (loaded.length === 0) {
		console.log(dim("  (none installed)"));
		console.log(dim(`  create one:  harmus plugins create my-plugin   (scaffolds .harmus/plugins/my-plugin)`));
		return 0;
	}
	for (const { plugin, dir, source } of loaded) {
		console.log(`\n${accent(plugin.name)} ${dim(`v${plugin.version ?? "0.0.0"} · ${source}`)}`);
		console.log(dim(`  ${dir}`));
		if (plugin.description) console.log(`  ${plugin.description}`);
		for (const t of plugin.tools ?? []) {
			console.log(`  ${green("tool")}    ${t.name} — ${t.description}`);
		}
		for (const c of plugin.commands ?? []) {
			console.log(`  ${green("cmd")}     ${c.name} — ${c.description}`);
		}
	}
	return 0;
}

function createPlugin(rawName: string, base: string): number {
	const name = rawName.replace(/[^a-z0-9-]/g, "-").toLowerCase();
	const dir = join(base, name);
	if (existsSync(dir)) {
		console.error(`harmus plugins create: already exists: ${dir}`);
		return 1;
	}
	mkdirSync(dir, { recursive: true });
	const toolName = name.replace(/-/g, "_");
	writeFileSync(join(dir, "index.ts"), PLUGIN_TEMPLATE.replaceAll("__NAME__", name).replaceAll("__TOOL__", toolName).replaceAll("__CMD__", toolName.replace(/_/g, "-")));
	writeFileSync(join(dir, "package.json"), PLUGIN_PKG(name));

	console.log(green(`✓ plugin scaffolded: ${dir}`));
	console.log(dim(`  edit index.ts, then run it:  harmus plugins run ${toolName.replace(/_/g, "-")} -- --help`));
	console.log(dim(`  the model can call ${toolName} in the next session automatically.`));
	return 0;
}

async function runPluginCommand(args: string[], cwd: string, root: string): Promise<number> {
	// `harmus plugins run <command> [--] [argv...]`
	const name = args[0];
	if (!name) {
		console.error("harmus plugins run <command> [argv…]");
		return 2;
	}
	const argv = args[1] === "--" ? args.slice(2) : args.slice(1);

	const loaded = await discoverPlugins(cwd);
	const runtime = await activate(loaded, cwd, root, true);
	const entry = runtime.commands.find((c) => c.command === name);
	if (!entry) {
		console.error(`harmus: no plugin command named ${name}`);
		const known = runtime.commands.map((c) => c.command).join(", ");
		if (known) console.error(`  available: ${known}`);
		return 1;
	}
	const ctx = {
		cwd,
		root,
		argv,
		session: { id: "cli", model: "n/a" },
		env: { HARMUS_CWD: cwd },
		stdout: (line: string) => console.log(line),
	};
	const code = await entry.run(argv, ctx);
	return typeof code === "number" ? code : 0;
}
