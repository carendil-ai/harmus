/**
 * TS-side settings helpers: read and edit `~/.harmus/config.json` and
 * `.harmus/settings.json` (the files the Rust core loads and merges).
 */

import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

export function globalConfigPath(): string {
	return join(homedir(), ".harmus", "config.json");
}

export function projectRoot(cwd: string): string {
	let dir = resolve(cwd);
	for (;;) {
		if (existsSync(join(dir, ".harmus")) || existsSync(join(dir, ".harmusignore"))) return dir;
		if (existsSync(join(dir, ".git"))) return dir;
		const parent = join(dir, "..");
		if (parent === dir) break;
		dir = parent;
	}
	return resolve(cwd);
}

export function projectSettingsPath(cwd: string): string {
	return join(projectRoot(cwd), ".harmus", "settings.json");
}

export function readJson(path: string): Record<string, any> {
	if (!existsSync(path)) return {};
	try {
		return JSON.parse(readFileSync(path, "utf8"));
	} catch {
		return {};
	}
}

export function writeJson(path: string, value: Record<string, any>) {
	mkdirSync(join(path, ".."), { recursive: true });
	writeFileSync(path, JSON.stringify(value, null, 2) + "\n");
}

/** Set a dotted key (e.g. `model`, `providers.ollama.baseUrl`) in a file. */
export function setDotted(path: string, key: string, value: unknown) {
	const root = readJson(path);
	let node: Record<string, any> = root;
	const parts = key.split(".");
	for (const p of parts.slice(0, -1)) {
		if (typeof node[p] !== "object" || node[p] === null) node[p] = {};
		node = node[p];
	}
	node[parts[parts.length - 1]] = value;
	writeJson(path, root);
}

export function prettyModel(id: string): string {
	return id;
}
