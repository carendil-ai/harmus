# Getting started

Five minutes from zero to a running agent.

## 1. Install

**Linux / macOS**

```sh
curl -fsSL https://raw.githubusercontent.com/carendil-ai/harmus/main/install.sh | sh
```

**Windows (PowerShell)**

```powershell
irm https://raw.githubusercontent.com/carendil-ai/harmus/main/install.ps1 | iex
```

The installer:

1. installs Bun and the Rust toolchain if missing,
2. builds `harmus-core` (the engine) and `harmus-tui` (the interface),
3. puts `harmus`, `harmus-core`, `harmus-tui` into `~/.harmus/bin` and adds
   it to PATH.

Building from a local checkout:

```sh
git clone https://github.com/carendil-ai/harmus
cd harmus && sh install.sh --src "$(pwd)"
```

## 2. Pick a model

Any provider, local or hosted:

```sh
harmus models                          # everything reachable
export ANTHROPIC_API_KEY=sk-ant-…      # or OPENAI_API_KEY, GEMINI_API_KEY, …
harmus models --set anthropic/claude-sonnet-4-5-20250929
```

Local, no API key:

```sh
ollama serve                           # or LM Studio / llama.cpp server
harmus models                          # shows ollama/* models, marked local
harmus models --set ollama/llama3.3
```

## 3. Initialize the project

```sh
cd my-project
harmus init
```

Creates:

- `harmus.md` — the context file with your project instructions
- `.harmus/` — the agent directory (settings, sessions, plugins, skills)
- `.harmusignore` — paths the search tools skip

## 4. Run

Interactive:

```sh
harmus              # the OpenTUI interface
harmus tui --model ollama/llama3.3
```

One-shot:

```sh
harmus ask "find the failing test and fix it"
harmus ask "summarize the build" --model openai/gpt-5.1
```

## 5. Verify

```sh
harmus doctor       # environment report + offline agent-loop self-test
```

`harmus doctor` runs a full tool-calling loop against the offline mock
provider, so "all checks passed" means the entire pipeline — model stream,
tool execution, event flow — works, without spending tokens.

## What next

- [Context files](context-files.md) — harmus.md, AGENTS.md, skills, agents
- [Models](models.md) — every provider and how resolution works
- [Plugins](plugins.md) — the Plugin Development SDK
- [CLI reference](cli-reference.md) — every command and flag
- [Architecture](architecture.md) — how the layers fit together
