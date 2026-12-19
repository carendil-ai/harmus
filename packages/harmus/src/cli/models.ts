/**
 * `harmus models` — list, filter, inspect, test, and set the model.
 */

import { CoreBridge } from "../core-bridge.ts";
import { findCore } from "../binaries.ts";
import { CATALOG, PROVIDER_LABELS, contextLabel } from "../models.ts";
import { bold, dim, green, red, accent } from "../ansi.ts";
import { globalConfigPath, projectSettingsPath, readJson, setDotted } from "../settings.ts";

interface CoreModel {
        id: string;
        provider: string;
        model: string;
        name: string;
        kind: "api" | "local";
        context?: number;
        tools?: boolean;
}

export async function cmdModels(args: string[]): Promise<number> {
        let provider: string | undefined;
        let query: string | undefined;
        for (let i = 0; i < args.length; i++) {
                if (args[i] === "--provider" || args[i] === "-p") provider = args[++i];
                else if (args[i] === "--set") return setModel(args[++i], false);
                else if (args[i] === "--set-global") return setModel(args[++i], true);
                else if (args[i] === "--test" || args[i] === "test") return testModel(args[i + 1]);
                else if (args[i] === "--info" || args[i] === "info") return modelInfo(args[i + 1]);
                else if (!args[i].startsWith("-") && args[i] !== "test" && args[i] !== "info") query = args[i];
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

        const byProvider = new Map<string, CoreModel[]>();
        for (const m of models) {
                const list = byProvider.get(m.provider) ?? [];
                list.push(m);
                byProvider.set(m.provider, list);
        }

        console.log(bold("Harmus models — API and local") + dim(`  (current: ${current ?? "unset"})`));
        for (const [prov, list] of byProvider) {
                console.log(`\n${accent(PROVIDER_LABELS[prov] ?? prov)}${dim(` — ${prov}`)}`);
                for (const m of list.slice(0, 25)) {
                        const nice = catalog.get(m.id)?.name ?? m.name;
                        const ctx = m.context ? dim(` ${contextLabel(m.context)} ctx`) : "";
                        const tools = m.tools === false ? dim(" no-tools") : "";
                        const mark = m.id === current ? green(" ●") : "";
                        console.log(`  ${m.id.padEnd(52)} ${nice}${ctx}${tools}${mark}`);
                }
                if (list.length > 25) console.log(dim(`  … ${list.length - 25} more`));
        }
        console.log(dim("\nset one:  harmus models --set <id>        (project .harmus/settings.json)"));
        console.log(dim("global:   harmus models --set-global <id> (~/.harmus/config.json)"));
        console.log(dim("inspect:  harmus models info <id> · test: harmus models test <id>"));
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

async function modelInfo(id: string | undefined): Promise<number> {
        const bridge = new CoreBridge(findCore(), process.cwd());
        await bridge.start();
        try {
                const info = await bridge.request("model.info", { model: id });
                console.log(bold(info.id));
                console.log(`  provider      : ${info.provider}`);
                console.log(`  kind          : ${info.kind}`);
                console.log(`  context window: ${info.contextWindow}`);
                console.log(`  tool calling  : ${info.tools ? "yes" : "no"}`);
                console.log(`  streaming     : ${info.streaming ? "yes" : "no"}`);
                console.log(`  max output    : ${info.maxOutputTokens}`);
                return 0;
        } catch (e) {
                console.error(`${red("harmus:")} ${String(e)}`);
                return 1;
        } finally {
                await bridge.shutdown();
        }
}

async function testModel(id: string | undefined): Promise<number> {
        const bridge = new CoreBridge(findCore(), process.cwd());
        await bridge.start();
        try {
                const result = await bridge.request("provider.test", { model: id });
                if (result.ok) {
                        console.log(green(`✓ ${result.model} responded in ${result.latencyMs}ms`));
                        if (result.text) console.log(dim(`  ${result.text}`));
                        return 0;
                }
                console.error(red(`✗ ${result.model} failed in ${result.latencyMs}ms`));
                if (result.error) console.error(`  ${result.error}`);
                return 1;
        } catch (e) {
                console.error(`${red("harmus:")} ${String(e)}`);
                return 1;
        } finally {
                await bridge.shutdown();
        }
}

export async function cmdModelsLocal(): Promise<number> {
        const bridge = new CoreBridge(findCore(), process.cwd());
        await bridge.start();
        const result = await bridge.request("models.list", { provider: "ollama" });
        const local: CoreModel[] = ((result.models ?? []) as CoreModel[]).filter((m) => m.kind === "local");
        const lm = await bridge.request("models.list", { provider: "local" });
        const lmstudio: CoreModel[] = ((lm.models ?? []) as CoreModel[]).filter((m) => m.kind === "local");
        await bridge.shutdown();
        console.log(bold("local models"));
        for (const m of [...local, ...lmstudio]) console.log(`  ${m.id}`);
        if (local.length + lmstudio.length === 0) {
                console.log("  (none detected — is `ollama serve` or LM Studio running?)");
        }
        return 0;
}
