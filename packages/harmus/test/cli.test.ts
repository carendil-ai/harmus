import { describe, expect, test } from "bun:test";
import { mkdtempSync, writeFileSync, mkdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { discoverPlugins } from "../src/plugins/loader.ts";
import { projectRoot, setDotted, readJson, writeJson } from "../src/settings.ts";

function tempProject() {
	const dir = mkdtempSync(join(tmpdir(), "harmus-cli-"));
	mkdirSync(join(dir, ".harmus", "plugins", "noop"), { recursive: true });
	return dir;
}

describe("settings helpers", () => {
	test("projectRoot finds .harmus", () => {
		const dir = tempProject();
		expect(projectRoot(dir)).toBe(dir);
		rmSync(dir, { recursive: true, force: true });
	});

	test("setDotted writes nested keys", () => {
		const dir = tempProject();
		const path = join(dir, ".harmus", "settings.json");
		setDotted(path, "providers.ollama.baseUrl", "http://gpu.lan:11434/v1");
		const value = readJson(path);
		expect(value.providers.ollama.baseUrl).toBe("http://gpu.lan:11434/v1");
		rmSync(dir, { recursive: true, force: true });
	});

	test("writeJson then readJson round-trips", () => {
		const dir = tempProject();
		const path = join(dir, "config.json");
		writeJson(path, { model: "mock/echo" });
		expect(readJson(path).model).toBe("mock/echo");
		rmSync(dir, { recursive: true, force: true });
	});
});

describe("plugin discovery", () => {
	test("finds project plugins and their tools", async () => {
		const dir = tempProject();
		const pluginDir = join(dir, ".harmus", "plugins", "noop");
		writeFileSync(
			join(pluginDir, "index.ts"),
			`import { definePlugin, defineTool } from "@carendil-ai/harmus-plugin-sdk";
			const ping = defineTool({
				name: "noop_ping",
				description: "noop",
				inputSchema: { type: "object" },
				execute: () => ({ output: "pong" }),
			});
			export default definePlugin({ name: "noop", tools: [ping] });
			`,
		);
		const loaded = await discoverPlugins(dir);
		expect(loaded.length).toBe(1);
		expect(loaded[0].plugin.name).toBe("noop");
		expect(loaded[0].plugin.tools?.[0].name).toBe("noop_ping");
		expect(loaded[0].source).toBe("project");
		rmSync(dir, { recursive: true, force: true });
	});

	test("ignores non-plugin directories", async () => {
		const dir = tempProject();
		const stray = join(dir, ".harmus", "plugins", "not-a-plugin");
		mkdirSync(stray, { recursive: true });
		writeFileSync(join(stray, "notes.txt"), "nothing here");
		const loaded = await discoverPlugins(dir);
		expect(loaded.length).toBe(0);
		rmSync(dir, { recursive: true, force: true });
	});
});
