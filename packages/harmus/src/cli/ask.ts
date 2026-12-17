/**
 * `harmus ask` / `harmus run` — one-shot agent request through the RPC
 * bridge, with plugins active: plugin tools are callable by the model and
 * plugin hooks observe every event.
 */

import { CoreBridge } from "../core-bridge.ts";
import { discoverPlugins } from "../plugins/loader.ts";
import { activate, bindToBridge } from "../plugins/runtime.ts";
import { renderEvent } from "../ui.ts";
import { findCore } from "../binaries.ts";
import { dim } from "../ansi.ts";
import { projectRoot } from "../settings.ts";

export async function cmdAsk(args: string[]): Promise<number> {
	// Split flags from the prompt (the prompt is the remaining words, in
	// quotes or not).
	const promptParts: string[] = [];
	let model: string | undefined;
	let cwd = process.cwd();
	let quiet = false;
	for (let i = 0; i < args.length; i++) {
		const a = args[i];
		if (a === "--model" || a === "-m") model = args[++i];
		else if (a === "--cwd") cwd = args[++i];
		else if (a === "--quiet") quiet = true;
		else promptParts.push(a);
	}
	const prompt = promptParts.join(" ").trim();
	if (!prompt) {
		console.error('harmus ask: missing prompt — e.g. harmus ask "explain the build"');
		return 2;
	}

	const root = projectRoot(cwd);
	const bridge = new CoreBridge(findCore(), cwd);
	await bridge.start();

	// Plugins.
	const loaded = await discoverPlugins(cwd);
	const runtime = await activate(loaded, cwd, root, quiet);
	if (!quiet && loaded.length > 0) {
		console.error(dim(`plugins: ${runtime.pluginNames.join(", ")}`));
	}

	// Session.
	const session = await bridge.request("session.create", {
		cwd,
		model,
		tools: runtime.toolSpecs,
	});

	// Wire tools + plugin hooks, then the human event renderer.
	bindToBridge(bridge, runtime, { id: session.sessionId, model: session.model });
	if (!quiet) {
		bridge.onEvent((event) => {
			const line = renderEvent(event);
			if (line !== null) console.log(line);
		});
	} else {
		bridge.onEvent(() => {});
	}

	try {
		const result = await bridge.request("session.send", {
			sessionId: session.sessionId,
			text: prompt,
			cwd,
		});
		const usage = result.usage ?? { input_tokens: 0, output_tokens: 0 };
		if (!quiet) {
			console.log("");
			console.error(
				dim(
					`# ${result.turns} turn(s), ${result.toolCalls} tool call(s), ${usage.input_tokens} in / ${usage.output_tokens} out tokens · session ${session.sessionId}`,
				),
			);
		}
	} catch (e) {
		console.error(`\nharmus: ${String(e)}`);
		await bridge.shutdown();
		return 1;
	}

	await bridge.shutdown();
	return 0;
}

export async function cmdRun(args: string[]): Promise<number> {
	return cmdAsk(args);
}
