/**
 * The plugin runtime: wires loaded plugins into the core bridge.
 *
 * - plugin tools become external tools the model can call
 * - plugin event hooks observe every core event
 * - plugin setup hooks run at load time
 */

import type { CoreEvent, ExternalToolSpec } from "../core-bridge.ts";
import type { CoreBridge } from "../core-bridge.ts";
import type { HarmusPlugin, PluginContext, ToolContext } from "@carendil-ai/harmus-plugin-sdk";
import type { LoadedPlugin } from "./loader.ts";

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
        /** Events forwarded to every plugin's onEvent. */
        handleEvent: (event: CoreEvent) => Promise<void>;
}

export async function activate(
        loaded: LoadedPlugin[],
        cwd: string,
        root: string,
        quiet = false,
): Promise<PluginRuntime> {
        const toolSpecs: ExternalToolSpec[] = [];
        const executors = new Map<string, (input: Record<string, unknown>) => Promise<{ output: string; error?: boolean }>>();
        const commands: PluginCommandEntry[] = [];
        const plugins: HarmusPlugin[] = [];

        // The current session identity; the host sets it once a session exists.
        let runtimeSession: { id: string; model: string } | null = null;

        const log = (line: string) => {
                if (!quiet) console.log(line);
        };

        for (const { plugin, dir } of loaded) {
                plugins.push(plugin);
                const baseCtx: PluginContext = {
                        pluginDir: dir,
                        cwd,
                        root,
                        log: (line: string) => console.log(`[${plugin.name}] ${line}`),
                };

                // setup hook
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

                // tools
                for (const tool of plugin.tools ?? []) {
                        if (/^(read|write|edit|bash|glob|grep|ls)$/.test(tool.name)) {
                                console.error(`harmus: plugin ${plugin.name} tool ${tool.name} collides with a built-in; skipped`);
                                continue;
                        }
                        toolSpecs.push({
                                name: tool.name,
                                description: tool.description,
                                inputSchema: tool.inputSchema as Record<string, unknown>,
                        });
                        executors.set(tool.name, async (input: Record<string, unknown>) => {
                                const ctx: ToolContext = {
                                        cwd,
                                        root,
                                        session: runtimeSession ?? { id: "unknown", model: "unknown" },
                                        env: {
                                                HARMUS_PLUGIN: plugin.name,
                                                HARMUS_CWD: cwd,
                                        },
                                };
                                return await tool.execute(input, ctx);
                        });
                }

                // commands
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
                handleEvent: async (event: CoreEvent) => {
                        for (const { plugin, dir } of loaded) {
                                if (plugin.onEvent) {
                                        try {
                                                await plugin.onEvent(event, { pluginDir: dir, cwd, root, log: () => {} });
                                        } catch {
                                                /* hook errors never break the loop */
                                        }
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
