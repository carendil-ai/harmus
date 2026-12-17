/**
 * Plugin discovery and loading.
 *
 * Search order:
 *  1. `.harmus/plugins/*` in the project
 *  2. `~/.harmus/plugins/*` globally
 *  3. workspace packages with the `harmus-plugin` keyword (node_modules)
 *
 * A plugin directory exports its `HarmusPlugin` as the default export or as
 * `plugin` from `index.ts` (or the `main` field of its package.json).
 */

import type { HarmusPlugin } from "@carendil-ai/harmus-plugin-sdk";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, symlinkSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

// Make the SDK importable from any plugin on disk (`.harmus/plugins/...`
// has no node_modules of its own): resolve the specifier to the SDK that
// ships with this CLI installation.
try {
        const sdkPath = resolveSDK();
        if (sdkPath) {
                // deno-lint-ignore no-explicit-any
                (Bun as any).plugin({
                        name: "harmus-plugin-sdk-resolver",
                        // deno-lint-ignore no-explicit-any
                        setup(build: any) {
                                build.onResolve({ filter: /^@carendil-ai\/harmus-plugin-sdk$/ }, () => ({ path: sdkPath }));
                        },
                });
        }
} catch {
        /* older Bun or unsupported environment: plugins should install the SDK themselves */
}

function resolveSDK(): string | null {
        const candidates = [
                // Workspace layout (repo + bun workspaces).
                new URL("../../../harmus-plugin-sdk/src/index.ts", import.meta.url).pathname,
                // npm layout (installed package with a sibling SDK).
                new URL("../../node_modules/@carendil-ai/harmus-plugin-sdk/src/index.ts", import.meta.url).pathname,
        ];
        for (const c of candidates) {
                if (existsSync(c)) return c;
        }
        return null;
}

export interface LoadedPlugin {
        plugin: HarmusPlugin;
        dir: string;
        source: "project" | "global" | "node_modules";
}

export async function discoverPlugins(cwd: string): Promise<LoadedPlugin[]> {
        const out: LoadedPlugin[] = [];
        const seen = new Set<string>();

        const roots: Array<[string, LoadedPlugin["source"]]> = [
                [join(cwd, ".harmus", "plugins"), "project"],
                [join(homedir(), ".harmus", "plugins"), "global"],
        ];

        for (const [root, source] of roots) {
                if (!existsSync(root)) continue;
                for (const entry of readdirSync(root)) {
                        const dir = join(root, entry);
                        if (!statSync(dir).isDirectory()) continue;
                        if (entry.startsWith(".") || entry === "node_modules") continue;
                        const loaded = await loadPluginDir(dir);
                        if (loaded && !seen.has(loaded.plugin.name)) {
                                seen.add(loaded.plugin.name);
                                out.push({ ...loaded, source });
                        }
                }
        }

        // node_modules with the harmus-plugin keyword.
        const nm = join(cwd, "node_modules");
        if (existsSync(nm)) {
                for (const scope of ["", "@carendil-ai"]) {
                        const base = scope ? join(nm, scope) : nm;
                        if (!existsSync(base)) continue;
                        for (const entry of readdirSync(base)) {
                                const dir = join(base, entry);
                                if (!statSync(dir).isDirectory()) continue;
                                const pkgPath = join(dir, "package.json");
                                if (!existsSync(pkgPath)) continue;
                                try {
                                        const pkg = JSON.parse(readFileSync(pkgPath, "utf8"));
                                        if (!pkg.keywords?.includes("harmus-plugin")) continue;
                                        const loaded = await loadPluginDir(dir);
                                        if (loaded && !seen.has(loaded.plugin.name)) {
                                                seen.add(loaded.plugin.name);
                                                out.push({ ...loaded, source: "node_modules" });
                                        }
                                } catch {
                                        /* malformed package.json */
                                }
                        }
                }
        }

        return out;
}

async function loadPluginDir(dir: string): Promise<LoadedPlugin | null> {
        const pkgPath = join(dir, "package.json");
        let entry = join(dir, "index.ts");
        if (existsSync(pkgPath)) {
                try {
                        const pkg = JSON.parse(readFileSync(pkgPath, "utf8"));
                        if (pkg.main) entry = join(dir, pkg.main);
                } catch {
                        return null;
                }
        }
        if (!existsSync(entry)) {
                // Also accept .js / .tsx spellings.
                for (const alt of ["index.js", "index.tsx", "plugin.ts", "plugin.js"]) {
                        if (existsSync(join(dir, alt))) {
                                entry = join(dir, alt);
                                break;
                        }
                }
        }
        if (!existsSync(entry)) return null;

        // Give the plugin a node_modules link to the SDK so it can import
        // `@carendil-ai/harmus-plugin-sdk` without its own install step.
        linkSdk(dir);

        try {
                const mod: any = await import(entry);
                const plugin: HarmusPlugin | undefined = mod.default ?? mod.plugin ?? (typeof mod === "object" && "name" in mod ? mod : undefined);
                if (!plugin || typeof plugin !== "object" || !plugin.name) return null;
                return {
                        plugin: {
                                ...plugin,
                                name: plugin.name ?? resolve(dir).split("/").pop()!,
                        },
                        dir: resolve(dir),
                        source: "project",
                };
        } catch (e) {
                console.error(`harmus: failed to load plugin at ${dir}: ${String(e)}`);
                return null;
        }
}

/** Link `<pluginDir>/node_modules/@carendil-ai/harmus-plugin-sdk` to the SDK
 * shipped with this CLI, so bare imports resolve for local plugins. */
function linkSdk(pluginDir: string) {
        try {
                const sdk = resolveSDK();
                if (!sdk) return;
                const target = join(pluginDir, "node_modules", "@carendil-ai", "harmus-plugin-sdk");
                if (existsSync(target)) return;
                mkdirSync(join(pluginDir, "node_modules", "@carendil-ai"), { recursive: true });
                symlinkSync(resolve(join(sdk, "..")), target, "dir");
        } catch {
                /* non-fatal: published plugins bring their own dependencies */
        }
}
