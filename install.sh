#!/usr/bin/env sh
# Harmus installer — Linux and macOS.
#
# Installs: the `harmus` CLI (TypeScript on Bun), the Rust binaries
# `harmus-core` and `harmus-tui` (the OpenTUI interface), and the bundled
# plugin SDK, into ~/.harmus by default.
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/carendil-ai/harmus/main/install.sh | sh
#
# Options (env or flags):
#   HARMUS_REPO     git repo to install from   (default: carendil-ai/harmus)
#   HARMUS_TAG      tag or branch              (default: main)
#   HARMUS_HOME     install root               (default: ~/.harmus)
#   HARMUS_SRC_DIR  existing checkout to build from instead of cloning
#   HARMUS_SKIP_TUI set to 1 to skip building the TUI (skips OpenTUI native)

set -eu

REPO="${HARMUS_REPO:-carendil-ai/harmus}"
TAG="${HARMUS_TAG:-main}"
HOME_DIR="${HARMUS_HOME:-$HOME/.harmus}"
SRC_DIR="${HARMUS_SRC_DIR:-}"
BIN_DIR="$HOME_DIR/bin"
SKIP_TUI="${HARMUS_SKIP_TUI:-0}"

say() { printf '\033[36mharmus:\033[0m %s\n' "$1"; }
die() { printf '\033[31mharmus:\033[0m %s\n' "$1" >&2; exit 1; }

# --- 0. option flags -------------------------------------------------------
while [ $# -gt 0 ]; do
	case "$1" in
	--repo) REPO="$2"; shift 2 ;;
	--tag) TAG="$2"; shift 2 ;;
	--home) HOME_DIR="$2"; shift 2 ;;
	--src) SRC_DIR="$2"; shift 2 ;;
	--skip-tui) SKIP_TUI=1; shift ;;
	--help|-h)
		echo "usage: install.sh [--repo owner/name] [--tag ref] [--home dir] [--src dir] [--skip-tui]"
		exit 0 ;;
	*) die "unknown flag: $1" ;;
	esac
done

# --- 1. dependencies -------------------------------------------------------
command -v git >/dev/null 2>&1 || die "git is required. Install it first: https://git-scm.com/downloads"

if ! command -v bun >/dev/null 2>&1; then
	say "installing Bun (the TypeScript runtime harmus runs on)…"
	curl -fsSL https://bun.sh/install | bash
	# pick it up in this shell
	BUN_DIR="$HOME/.bun/bin"
	export PATH="$BUN_DIR:$PATH"
fi
command -v bun >/dev/null 2>&1 || die "Bun did not install — see https://bun.sh and install manually"

if ! command -v cargo >/dev/null 2>&1; then
	say "installing the Rust toolchain (for the harmus Rust core)…"
	curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal
	export PATH="$HOME/.cargo/bin:$PATH"
fi
command -v cargo >/dev/null 2>&1 || die "Rust did not install — see https://rustup.rs"

# --- 2. sources ------------------------------------------------------------
if [ -z "$SRC_DIR" ]; then
	SRC_DIR="$HOME_DIR/src"
	if [ -d "$SRC_DIR/.git" ] || [ -f "$SRC_DIR/package.json" ]; then
		say "updating existing checkout at $SRC_DIR…"
		git -C "$SRC_DIR" fetch --tags --quiet 2>/dev/null || true
		git -C "$SRC_DIR" checkout -q "$TAG" 2>/dev/null || true
		git -C "$SRC_DIR" pull --ff-only --quiet 2>/dev/null || true
	else
		say "cloning $REPO ($TAG) to $SRC_DIR…"
		mkdir -p "$HOME_DIR"
		git clone -q --depth 1 --branch "$TAG" "https://github.com/$REPO.git" "$SRC_DIR"
	fi
fi
[ -f "$SRC_DIR/package.json" ] || die "no Harmus sources at $SRC_DIR (expected package.json)"

# --- 3. TypeScript layer ----------------------------------------------------
say "installing TypeScript dependencies (bun install)…"
( cd "$SRC_DIR" && bun install )

# --- 4. Rust core ----------------------------------------------------------
say "building harmus-core (Rust)…"
( cd "$SRC_DIR/crates" && cargo build --release -p harmus-core )

# --- 5. OpenTUI interface ---------------------------------------------------
if [ "$SKIP_TUI" != "1" ]; then
	say "fetching the OpenTUI native library and building harmus-tui…"
	if eval "$( cd "$SRC_DIR" && sh scripts/fetch-opentui-native.sh )"; then
		if ( cd "$SRC_DIR/crates" && OPENTUI_LIB_DIR="$SRC_DIR/crates/opentui-native/lib" cargo build --release -p harmus-tui ); then
			say "harmus-tui built (OpenTUI interface)."
		else
			say "harmus-tui build failed — continuing without the TUI (harmus ask still works)."
			say "  hint: re-run with HARMUS_SKIP_TUI=1 to silence, or check docs/architecture.md"
		fi
	else
		say "could not fetch the OpenTUI native library — skipping the TUI (harmus ask still works)."
	fi
fi

# --- 6. install ------------------------------------------------------------
say "installing binaries into $BIN_DIR…"
mkdir -p "$BIN_DIR"
cp "$SRC_DIR/crates/target/release/harmus-core" "$BIN_DIR/harmus-core"
[ -f "$SRC_DIR/crates/target/release/harmus-tui" ] && cp "$SRC_DIR/crates/target/release/harmus-tui" "$BIN_DIR/harmus-tui"

# The `harmus` launcher: Bun runs the TypeScript CLI from the checkout.
cat > "$BIN_DIR/harmus" <<LAUNCHER
#!/usr/bin/env sh
# Harmus CLI launcher — created by install.sh
export HARMUS_BIN_DIR="$BIN_DIR"
export HARMUS_REPO_DIR="$SRC_DIR"
exec bun "$SRC_DIR/packages/harmus/src/bin.ts" "\$@"
LAUNCHER
chmod +x "$BIN_DIR/harmus"

# --- 7. PATH ---------------------------------------------------------------
case ":$PATH:" in
	*":$BIN_DIR:"*) ;;
	*)
		PROFILE=""
		for f in "$HOME/.profile" "$HOME/.zprofile" "$HOME/.bash_profile" "$HOME/.zshrc"; do
			if [ -f "$f" ]; then PROFILE="$f"; break; fi
		done
		if [ -n "$PROFILE" ]; then
			grep -q "HARMUS_BIN_DIR" "$PROFILE" 2>/dev/null || {
				printf '\n# Harmus (added by install.sh)\nexport HARMUS_BIN_DIR="%s"\nexport PATH="$HARMUS_BIN_DIR:$PATH"\n' "$BIN_DIR" >> "$PROFILE"
				say "added $BIN_DIR to PATH via $PROFILE (open a new terminal, or: export PATH=\"$BIN_DIR:\$PATH\")"
			}
		else
			say "add $BIN_DIR to your PATH to use the harmus command"
		fi
		;;
esac

# --- 8. done ---------------------------------------------------------------
HARMUS="$BIN_DIR/harmus"
say "installed."
echo ""
echo "  harmus      $( [ -x "$HARMUS" ] && echo "$HARMUS" )"
echo "  harmus-core $BIN_DIR/harmus-core"
	[ -f "$BIN_DIR/harmus-tui" ] && echo "  harmus-tui  $BIN_DIR/harmus-tui (OpenTUI interface)"
echo ""
echo "next steps:"
echo "  1. harmus models            # pick a model (API key or local runtime)"
echo "  2. harmus init              # scaffold .harmus/, harmus.md, .harmusignore"
echo "  3. harmus                   # the interactive TUI — or harmus ask \"...\""
echo "  docs: docs/ in the repo · https://github.com/$REPO"
echo ""
say "Harmus — by Carendil"
