/**
 * Curated model catalog for `harmus models` display: friendly names and
 * context windows merged over the live list the core returns.
 */

export interface CatalogEntry {
	id: string;
	name: string;
	context?: number;
}

export const CATALOG: CatalogEntry[] = [
	// Anthropic
	{ id: "anthropic/claude-sonnet-4-5-20250929", name: "Claude Sonnet 4.5", context: 200_000 },
	{ id: "anthropic/claude-opus-4-1-20250805", name: "Claude Opus 4.1", context: 200_000 },
	{ id: "anthropic/claude-haiku-4-5-20251029", name: "Claude Haiku 4.5", context: 200_000 },
	// OpenAI
	{ id: "openai/gpt-5.1", name: "GPT-5.1", context: 400_000 },
	{ id: "openai/gpt-5", name: "GPT-5", context: 400_000 },
	{ id: "openai/gpt-5-mini", name: "GPT-5 mini", context: 400_000 },
	// Google
	{ id: "google/gemini-2.5-pro", name: "Gemini 2.5 Pro", context: 1_048_576 },
	{ id: "google/gemini-2.5-flash", name: "Gemini 2.5 Flash", context: 1_048_576 },
	// Aggregators
	{ id: "openrouter/auto", name: "OpenRouter Auto", context: 0 },
	// Fast API hosts
	{ id: "groq/llama-3.3-70b-versatile", name: "Llama 3.3 70B (Groq)", context: 128_000 },
	{ id: "deepseek/deepseek-chat", name: "DeepSeek Chat", context: 128_000 },
	{ id: "mistral/mistral-large-latest", name: "Mistral Large", context: 128_000 },
	{ id: "xai/grok-4", name: "Grok 4", context: 256_000 },
	{ id: "together/meta-llama/Llama-3.3-70B-Instruct-Turbo", name: "Llama 3.3 70B Turbo (Together)", context: 131_072 },
	// Local (populated live by the core probing ollama / LM Studio)
];

export const PROVIDER_LABELS: Record<string, string> = {
	anthropic: "Anthropic",
	openai: "OpenAI",
	google: "Google",
	openrouter: "OpenRouter",
	groq: "Groq",
	deepseek: "DeepSeek",
	mistral: "Mistral",
	xai: "xAI",
	together: "Together",
	fireworks: "Fireworks",
	ollama: "Ollama (local)",
	local: "LM Studio / llama.cpp (local)",
	mock: "Mock (offline)",
};

export function contextLabel(ctx?: number): string {
	if (!ctx) return "";
	if (ctx >= 1_000_000) return `${(ctx / 1_048_576).toFixed(ctx >= 10_000_000 ? 0 : 1)}M`;
	if (ctx >= 1000) return `${Math.round(ctx / 1000)}K`;
	return String(ctx);
}
