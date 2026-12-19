/**
 * The plugin runtime: wires loaded plugins into the core bridge.
 *
 * - plugin tools become external tools the model can call
 * - plugin event hooks observe every core event
 * - plugin setup and session-start hooks run at the right time
 * - tool calls are time-limited and errors become model-visible results
 */

import type { CoreEvent, ExternalToolSpec } from "../core-bridge.ts";
import type { CoreBridge } from "../core-bridge.ts";
import type {
	HarmusPlugin,
	PluginConfig,
	PluginContext,
	PluginPermissions,
	ToolContext,
} from "@carendil-ai/harmus-plugin-sdk";
import type { LoadedPlugin } from "./loader.ts";
import { BUILTIN_TOOL_NAMES } from "./loader.ts";
import { resolve, sep } from "node:path";

const TOOL_TIMEOUT_MS = 60_000;

export interface PluginCommandEntry {
	plugin: string;
	command: string;
	description: string;
	run: (argv: string[], ctx: any) => Promise<number | void> | number | void;
}

export interface PluginRuntime {
	/** Tool specs to register with the core at session creation. */
	toolSpecs: ExternalToolSpec[];
	/** External tool executors keyed by tool name. */
	executors: Map<string, (input: Record<string, unknown>) => Promise<{ output: string; error?: boolean }>>;
	/** All plugin commands. */
	commands: PluginCommandEntry[];
	/** Names of loaded plugins. */
	pluginNames: string[];
	/** Set the live session identity for tool contexts. */
	setSession: (session: { id: string; model: string }) => void;
	/** Run `onSessionStart` for every plugin. */
	startSession: (session: { id: string; model: string }) => Promise<void>;
	/** Events forwarded to every plugin's onEvent. */
	handleEvent: (event: CoreEvent) => Promise<void>;
}

function resolvePathFor(cwd: string, root: string, permissions: Required<PluginPermissions>) {
	return (path: string): string => {
		if (permissions.filesystem === "none") {
			throw new Error("this plugin has filesystem permission \"none\"");
		}
		const absolute = resolve(cwd, path);
		const workspace = resolve(root);
		if (absolute !== workspace && !absolute.startsWith(workspace + sep)) {
			throw new Error(`path escapes the workspace: ${path}`);
		}
		return absolute;
	};
}

function contextFor(
	dir: string,
	cwd: string,
	root: string,
	config: PluginConfig,
	permissions: Required<PluginPermissions>,
	log: (line: string) => void,
): PluginContext {
	return { pluginDir: dir, cwd, root, config, permissions, log };
}

function toolContext(
	plugin: HarmusPlugin,
	dir: string,
	cwd: string,
	root: string,
	config: PluginConfig,
	permissions: Required<PluginPermissions>,
	session: { id: string; model: string },
): ToolContext {
	return {
		cwd,
		root,
		session,
		config,
		permissions,
		env: {
			HARMUS_PLUGIN: plugin.name,
			HARMUS_CWD: cwd,
			HARMUS_ROOT: root,
			HARMUS_SESSION_ID: session.id,
			HARMUS_MODEL: session.model,
		},
		resolvePath: resolvePathFor(cwd, root, permissions),
	};
}

function withTimeout<T>(promise: Promise<T>, ms: number, label: string): Promise<T> {
	return new Promise<T>((resolvePromise, reject) => {
		const timer = setTimeout(() => reject(new Error(`${label} timed out after ${Math.round(ms / 1000)}s`)), ms);
		promise.then(
			(value) => {
				clearTimeout(timer);
				resolvePromise(value);
			},
			(error) => {
				clearTimeout(timer);
				reject(error);
			},
		);
	});
}

export async function activate(
	loaded: LoadedPlugin[],
	cwd: string,
	root: string,
	quiet = false,
): Promise<PluginRuntime> {
	const toolSpecs: ExternalToolSpec[] = [];
	const executors = new Map<
		string,
		(input: Record<string, unknown>) => Promise<{ output: string; error?: boolean }>
	>();
	const commands: PluginCommandEntry[] = [];
	const plugins: HarmusPlugin[] = [];

	// The current session identity; the host sets it once a session exists.
	let runtimeSession: { id: string; model: string } | null = null;

	const log = (line: string) => {
		if (!quiet) console.log(line);
	};

	for (const { plugin, dir, permissions, config, validation } of loaded) {
		plugins.push(plugin);
		if (!quiet) {
			for (const warning of validation.warnings) console.error(`harmus: warning: ${warning}`);
		}
		const baseCtx = contextFor(dir, cwd, root, config, permissions, (line: string) => console.log(`[${plugin.name}] ${line}`));

		if (plugin.setup) {
			try {
				await plugin.setup(baseCtx);
				log(`plugin ${plugin.name} loaded`);
			} catch (e) {
				console.error(`harmus: plugin ${plugin.name} setup failed: ${String(e)}`);
			}
		} else {
			log(`plugin ${plugin.name} loaded`);
		}

		for (const tool of plugin.tools ?? []) {
			if (BUILTIN_TOOL_NAMES.includes(tool.name) || executors.has(tool.name)) {
				console.error(`harmus: plugin ${plugin.name} tool ${tool.name} collides with another tool; skipped`);
				continue;
			}
			toolSpecs.push({
				name: tool.name,
				description: tool.description,
				inputSchema: tool.inputSchema as Record<string, unknown>,
			});
			executors.set(tool.name, async (input: Record<string, unknown>) => {
				const session = runtimeSession ?? { id: "unknown", model: "unknown" };
				const ctx = toolContext(plugin, dir, cwd, root, config, permissions, session);
				try {
					const result = await withTimeout(
						Promise.resolve(tool.execute(input ?? {}, ctx)),
						TOOL_TIMEOUT_MS,
						`plugin tool ${plugin.name}/${tool.name}`,
					);
					if (!result || typeof result.output !== "string") {
						return { output: `plugin tool ${tool.name} returned no output`, error: true };
					}
					return { output: result.output, error: !!result.error };
				} catch (e) {
					return { output: `plugin tool ${tool.name} failed: ${String(e)}`, error: true };
				}
			});
		}

		for (const command of plugin.commands ?? []) {
			commands.push({
				plugin: plugin.name,
				command: command.name,
				description: command.description,
				run: command.run as any,
			});
		}
	}

	return {
		toolSpecs,
		executors,
		commands,
		pluginNames: plugins.map((p) => p.name),
		setSession: (session: { id: string; model: string }) => {
			runtimeSession = session;
		},
		startSession: async (session: { id: string; model: string }) => {
			runtimeSession = session;
			for (const { plugin, dir, permissions, config } of loaded) {
				if (!plugin.onSessionStart) continue;
				const ctx = {
					...contextFor(dir, cwd, root, config, permissions, () => {}),
					session,
				};
				try {
					await plugin.onSessionStart(ctx);
				} catch (e) {
					console.error(`harmus: plugin ${plugin.name} onSessionStart failed: ${String(e)}`);
				}
			}
		},
		handleEvent: async (event: CoreEvent) => {
			for (const { plugin, dir, permissions, config } of loaded) {
				if (!plugin.onEvent) continue;
				const ctx = contextFor(dir, cwd, root, config, permissions, () => {});
				try {
					await plugin.onEvent(event, ctx);
				} catch {
					/* hook errors never break the loop */
				}
			}
		},
	};
}

/** Bind the runtime into a live core bridge: external tools + event fanout. */
export function bindToBridge(bridge: CoreBridge, runtime: PluginRuntime, session: { id: string; model: string }) {
	runtime.setSession(session);
	for (const spec of runtime.toolSpecs) {
		const executor = runtime.executors.get(spec.name);
		if (!executor) continue;
		bridge.registerExternalTool(spec, executor);
	}
	bridge.onEvent((event) => {
		void runtime.handleEvent(event as unknown as import("@carendil-ai/harmus-plugin-sdk").CoreEvent);
	});
}
