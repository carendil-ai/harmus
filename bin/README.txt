Prebuilt Linux x64 binaries from this release (built and verified):
  harmus-core  — the Rust agent engine
  harmus-tui   — the OpenTUI interactive interface

Put this directory on your PATH (or run install.sh with --src pointing at
the source tree to build fresh binaries for your platform):
  export PATH="$PWD:$PATH"
  harmus version

The `harmus` launcher itself is created by install.sh (it runs the
TypeScript CLI on Bun). Quick manual start without install.sh:
  bun packages/harmus/src/bin.ts version
  HARMUS_BIN_DIR=$PWD bun packages/harmus/src/bin.ts ask "hi" --model mock/echo
