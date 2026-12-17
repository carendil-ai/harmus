/**
 * Public exports of the `@carendil-ai/harmus` package: the CoreBridge and
 * the plugin loader, for hosts that embed the CLI in their own apps.
 */

export { CoreBridge } from "./core-bridge.ts";
export type { CoreEvent, ExternalToolSpec, ExternalToolExecutor } from "./core-bridge.ts";
export { discoverPlugins } from "./plugins/loader.ts";
export { activate, bindToBridge } from "./plugins/runtime.ts";
export const VERSION = "1.0.0";
