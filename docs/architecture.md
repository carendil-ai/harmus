# Architecture

Harmus is deliberately split in three layers with one wire between them.

```
┌─────────────────────────────┐        ┌──────────────────────────────┐
│  packages/harmus            │        │  crates/harmus-tui           │
│  TypeScript on Bun           │        │  Rust on OpenTUI             │
│  - command routing          │        │  - chat interface            │
│  - configuration UX         │        │  - streaming transcript      │
│  - plugin runtime           │        │  - embeds harmus-core as lib  │
│  - model catalog            │        └──────────────────────────────┘
└────────────┬────────────────┘
             │ JSON-RPC over stdio (one JSON object per line)
             ▼
┌───────────────────────────────────────────────────────────────────┐
│  crates/harmus-core — the engine                                   │
│  agent loop · tools · sessions · context files · ignore · providers │
└───────────────────────────────────────────────────────────────────┘
```

## Why this split

- **The engine is Rust** (`harmus-core`). The agent loop, the seven
  built-in tools, session persistence, markdown-context loading,
  `.harmusignore`, and every model provider live here — small, fast, and
  testable without any network.
- **The interface is OpenTUI** (`harmus-tui`). It links `harmus-core`
  directly as a Rust library and runs agent turns on worker threads,
  streaming events into the OpenTUI Scrollback.
- **The app layer is TypeScript on Bun** (`packages/harmus`). Everything
  ergonomic — the CLI, config commands, the model catalog, and the plugin
  runtime — is where plugin authors live, so it belongs in the language
  plugins are written in.

## The JSON-RPC protocol

The TS CLI spawns `harmus-core rpc` and speaks JSON-RPC 2.0 over stdio,
one JSON object per line.

**Client → core (requests):**

| Method | Purpose |
| --- | --- |
| `initialize` | handshake: versions, agent dir |
| `ping` | liveness |
| `models.list` `{provider?, query?}` | provider catalogs + local models |
| `model.resolve` `{model?}` | what a model id resolves to |
| `tools.list` | built-in tool specs |
| `context.load` `{cwd}` | markdown files that will be injected |
| `config.get` `{cwd}` | merged configuration |
| `session.create` `{cwd, model?, tools?}` | new session; `tools` registers plugin tools |
| `session.send` `{sessionId, text}` | run one request through the loop |
| `session.cancel` `{sessionId}` | cancel the running request |
| `session.list` / `session.load` | saved sessions and transcripts |
| `shutdown` | clean exit |

**Core → client (notifications):** `harmus/event` carries the agent
stream — `turn_start`, `text_delta`, `tool_start`, `tool_end`, `usage`,
`turn_end`.

**Core → client (requests):** when the model calls a *plugin* tool, the
core sends a `harmus/externalTool` request with `{name, input}` and blocks
the loop until the client responds `{output, error}`. That is how a tool
written in TypeScript on Bun executes inside a Rust agent loop.

## The agent loop

One `session.send` request:

1. the user message is persisted to `.harmus/sessions/<id>.jsonl`;
2. the system prompt is assembled (identity, environment, `.harmusignore`
   patterns, every context file with its role, plugin tool list);
3. the provider streams a response — text deltas are events;
4. tool calls execute sequentially (built-in in Rust, plugin tools via the
   callback above); results return as tool-result blocks;
5. the loop continues until the model produces no tool calls, or the
   turn cap (`maxTurns`, default 48) is hit;
6. every message is appended to the JSONL transcript as it happens.

## Model providers

One trait, four protocol implementations:

| Implementation | Used by |
| --- | --- |
| Anthropic native (`/v1/messages`, SSE) | Anthropic |
| OpenAI-compatible (`/chat/completions`, SSE) | OpenAI, OpenRouter, Groq, DeepSeek, Mistral, xAI, Together, Fireworks, custom endpoints, Ollama's `/v1`, LM Studio, llama.cpp |
| Google Gemini native (`streamGenerateContent`, SSE) | Google |
| Mock (offline, in-process) | the test-suite and `harmus doctor` |

Everything streams; everything supports tool calling; `models.list`
probes each provider live and falls back to a curated catalog when
unreachable.

## OpenTUI notes

`harmus-tui` uses the `opentui` crate (v0.9.18), which links OpenTUI's
native renderer. The native library is not vendored in the repo: run
`scripts/fetch-opentui-native.sh` (the installers do this automatically),
which downloads the per-platform build from OpenTUI's GitHub release into
`crates/opentui-native/lib` and exports `OPENTUI_LIB_DIR` for cargo.
Linking is static by default, so the resulting binary is self-contained.
The native library includes FFmpeg under LGPL-2.1-or-later — see the
license files shipped inside the downloaded archive.

## Sessions

`.harmus/sessions/<timestamp>-<id>.jsonl` — a header record
(`type: session`, model, cwd, product), then every message as
`type: message` records with full content blocks. `harmus sessions show
<id>` replays a transcript; `harmus-core ask` prints the live stream the
same way the TUI would.

## Design lineage

Harmus's engine is a from-scratch Rust rebuild of the behavior of an
upstream coding-agent (its toolset, session format,
context-file conventions, and provider patterns), re-expressed for
Harmus's architecture. The project shares no code with, and is not
endorsed by, any upstream vendor.
