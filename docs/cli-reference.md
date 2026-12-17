# CLI reference

`harmus` — TypeScript on Bun. The engine it drives is the Rust
`harmus-core` (also a standalone CLI, see below).

```
harmus [command] [flags] [args]
```

## Top-level

| Command | What it does |
| --- | --- |
| *(none)* | launches the OpenTUI interactive interface |
| `tui [args…]` | same, args passed to `harmus-tui` (`--model`, `--cwd`, initial prompt) |
| `ask <prompt>` | one-shot agent request: full loop, tools, context, plugins |
| `run <prompt>` | alias of `ask` |
| `models [filter]` | model catalog grouped by provider; `local` subcommand filters local |
| `init` | scaffold `harmus.md`, `.harmus/`, `.harmusignore` |
| `context` | list loaded markdown files with roles (`--render` prints them) |
| `sessions` | list saved sessions; `show <id>` replays a transcript |
| `plugins` | list plugins; `create <name>` scaffolds; `run <cmd> -- [args]` executes |
| `config` | show merged config; `get <key>`; `set <key> <value> [--global]` |
| `doctor` | environment report + offline self-test |
| `version`, `help` | the obvious |

## Shared flags

| Flag | Meaning |
| --- | --- |
| `--model <id>` / `-m` | model for this invocation, any command |
| `--cwd <dir>` | working directory |
| `--quiet` | suppress event rendering (`ask`) |
| `--global` | operate on `~/.harmus/config.json` (`models --set`, `config set`) |

## Models

```
harmus models                        # full catalog, grouped
harmus models ollama                 # one provider
harmus models --set ollama/llama3.3          # project default (.harmus/settings.json)
harmus models --set-global anthropic/claude-sonnet-4-5-20250929
harmus models local                  # local runtimes only
```

## Config

Files, in merge order (later wins):

1. `~/.harmus/config.json` — global
2. `.harmus/settings.json` — project
3. env: `HARMUS_MODEL`, `HARMUS_PROVIDER`, `HARMUS_MAX_TURNS`,
   `HARMUS_BIN_DIR`, `HARMUS_REPO_DIR`, `HARMUS_HOME`, and
   `HARMUS_<PROVIDER>_API_KEY` aliases

Fields:

```json
{
	"model": "anthropic/claude-sonnet-4-5-20250929",
	"defaultProvider": null,
	"confirmBash": false,
	"maxTurns": 48,
	"providers": {
		"my-host": { "baseUrl": "https://…/v1", "apiKey": "…", "kind": "openai" }
	}
}
```

`harmus config set confirmBash true` makes `bash` tool calls wait for
approval in hosts that support it.

## harmus-core (the Rust engine, standalone)

```
harmus-core rpc                    # stdio JSON-RPC server (used by the TS CLI)
harmus-core ask <prompt> [--model id] [--cwd dir] [--json] [--max-turns n]
harmus-core models [--provider id]
harmus-core tools
harmus-core context [--cwd dir] [--render]
harmus-core sessions [--cwd dir]
harmus-core doctor
harmus-core version
```

`harmus-core ask --json` emits JSONL events — handy for scripting and
testing the engine without the TS layer.

## harmus-tui (the OpenTUI interface, standalone)

```
harmus-tui [--model provider/model] [--cwd dir] [initial prompt]
```

Inside the TUI:

| Key / command | Action |
| --- | --- |
| `Esc` / `Ctrl+C` | cancels a running turn; quits when idle |
| `Ctrl+L` | repaint the transcript |
| `/help` | command list |
| `/model <id>` | switch model mid-session |
| `/context` | list loaded context files |
| `/status` | session, model, token usage |
| `/clear` | clear the transcript view |
| `/quit` | leave |

## Environment variables (full list)

| Var | Purpose |
| --- | --- |
| `HARMUS_MODEL` | default model |
| `HARMUS_PROVIDER` | default provider for bare model names |
| `HARMUS_MAX_TURNS` | agent loop cap |
| `HARMUS_BIN_DIR` | where the harmus binaries live |
| `HARMUS_REPO_DIR` | source checkout (for the launcher) |
| `HARMUS_HOME` | override `~` for the global dir |
| `HARMUS_QUIET` | silence the TUI launcher banner |
| `OLLAMA_HOST` | local runtime address (also `HARMUS_OLLAMA_HOST`) |
| `HARMUS_LOCAL_BASE_URL` | LM Studio / llama.cpp server base |
| provider keys | see docs/models.md |

Inside `bash` tool calls, the model can see: `HARMUS_SESSION_ID`,
`HARMUS_MODEL`, `HARMUS_CWD`.
