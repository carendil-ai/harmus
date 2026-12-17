/**
 * Human-readable rendering of core events for `harmus ask` / `harmus run`.
 */

import type { CoreEvent } from "./core-bridge.ts";
import { accent, dim, red } from "./ansi.ts";

export function renderEvent(event: CoreEvent): string | null {
	switch (event.type) {
		case "turn_start":
			return null;
		case "text_delta":
			process.stdout.write(event.text ?? "");
			return null;
		case "tool_start": {
			const input = event.input ?? {};
			let preview = "";
			for (const key of ["command", "path", "pattern"]) {
				if (typeof input[key] === "string") {
					preview = String(input[key]);
					break;
				}
			}
			preview = preview.slice(0, 90);
			return `\n${accent("●")} ${event.name} ${dim(preview)}`;
		}
		case "tool_end": {
			const output = (event.output ?? "").split("\n").slice(0, 3).join("\n    ");
			const clipped = output.length > 400 ? output.slice(0, 400) + "…" : output;
			const mark = event.error ? red("✗") : dim("↳");
			return `${mark} ${clipped}`;
		}
		case "turn_end":
			return null;
		case "usage":
			return null;
		default:
			return null;
	}
}
