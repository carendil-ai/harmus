/**
 * Terminal styling without dependencies: a tiny ANSI helper.
 */

const supports = process.stdout.isTTY && !process.env.NO_COLOR;

export function bold(s: string): string {
	return supports ? `\x1b[1m${s}\x1b[22m` : s;
}
export function dim(s: string): string {
	return supports ? `\x1b[2m${s}\x1b[22m` : s;
}
export function accent(s: string): string {
	return supports ? `\x1b[36m${s}\x1b[39m` : s;
}
export function green(s: string): string {
	return supports ? `\x1b[32m${s}\x1b[39m` : s;
}
export function red(s: string): string {
	return supports ? `\x1b[31m${s}\x1b[39m` : s;
}
export function yellow(s: string): string {
	return supports ? `\x1b[33m${s}\x1b[39m` : s;
}
export function violet(s: string): string {
	return supports ? `\x1b[35m${s}\x1b[39m` : s;
}
