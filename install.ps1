# Harmus installer — Windows (PowerShell).
#
# Installs: the `harmus` CLI (TypeScript on Bun), the Rust binaries
# `harmus-core` and `harmus-tui` (the OpenTUI interface), and the bundled
# plugin SDK, into %USERPROFILE%\.harmus by default.
#
# Usage:
#   irm https://raw.githubusercontent.com/carendil-ai/harmus/main/install.ps1 | iex
#
# Options (set before invoking):
#   $env:HARMUS_REPO     git repo     (default: carendil-ai/harmus)
#   $env:HARMUS_TAG       tag/branch   (default: main)
#   $env:HARMUS_HOME      install root (default: ~\.harmus)
#   $env:HARMUS_SRC_DIR   existing checkout to build from
#   $env:HARMUS_SKIP_TUI  "1" to skip the TUI (and OpenTUI native setup)

$ErrorActionPreference = "Stop"

$Repo = if ($env:HARMUS_REPO) { $env:HARMUS_REPO } else { "carendil-ai/harmus" }
$Tag = if ($env:HARMUS_TAG) { $env:HARMUS_TAG } else { "main" }
$HomeDir = if ($env:HARMUS_HOME) { $env:HARMUS_HOME } else { Join-Path $env:USERPROFILE ".harmus" }
$SrcDir = if ($env:HARMUS_SRC_DIR) { $env:HARMUS_SRC_DIR } else { Join-Path $HomeDir "src" }
$BinDir = Join-Path $HomeDir "bin"
$SkipTui = ($env:HARMUS_SKIP_TUI -eq "1")

function Say($msg) { Write-Host "harmus: $msg" -ForegroundColor Cyan }
function Die($msg) { Write-Host "harmus: $msg" -ForegroundColor Red; exit 1 }

# --- 1. dependencies -------------------------------------------------------
if (-not (Get-Command git -ErrorAction SilentlyContinue)) { Die "git is required: https://git-scm.com/download/win" }

if (-not (Get-Command bun -ErrorAction SilentlyContinue)) {
	Say "installing Bun (the TypeScript runtime harmus runs on)…"
	irm bun.sh/install.ps1 | iex
	$env:Path = "$env:USERPROFILE\.bun\bin;" + $env:Path
}
if (-not (Get-Command bun -ErrorAction SilentlyContinue)) { Die "Bun did not install: https://bun.sh" }

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
	Say "installing the Rust toolchain (for the harmus Rust core)…"
	Invoke-WebRequest https://win.rustup.rs/x86_64 -OutFile "$env:TEMP\rustup-init.exe" -UseBasicParsing
	& "$env:TEMP\rustup-init.exe" -y --profile minimal | Out-Null
	$env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { Die "Rust did not install: https://rustup.rs" }

# --- 2. sources ------------------------------------------------------------
if (-not (Test-Path (Join-Path $SrcDir "package.json"))) {
	Say "cloning $Repo ($Tag) to $SrcDir…"
	New-Item -ItemType Directory -Force -Path $HomeDir | Out-Null
	git clone --depth 1 --branch $Tag "https://github.com/$Repo.git" $SrcDir
	if (-not $?) { Die "git clone failed" }
}

# --- 3. TypeScript layer ----------------------------------------------------
Say "installing TypeScript dependencies (bun install)…"
Push-Location $SrcDir
bun install

# --- 4. Rust core ----------------------------------------------------------
Say "building harmus-core (Rust)…"
Push-Location (Join-Path $SrcDir "crates")
cargo build --release -p harmus-core
if (-not $?) { Pop-Location; Pop-Location; Die "cargo build harmus-core failed" }

# --- 5. OpenTUI interface ---------------------------------------------------
if (-not $SkipTui) {
	Say "fetching the OpenTUI native library and building harmus-tui…"
	$OpentuiVersion = "0.9.18"
	$LibDir = Join-Path $SrcDir "crates\opentui-native\lib"
	if (-not (Test-Path (Join-Path $LibDir "opentui.h"))) {
		$zip = "opentui-native-v$OpentuiVersion-windows-x64.zip"
		$url = "https://github.com/anomalyco/opentui/releases/download/v$OpentuiVersion/$zip"
		New-Item -ItemType Directory -Force -Path $LibDir | Out-Null
		Invoke-WebRequest $url -OutFile "$env:TEMP\$zip" -UseBasicParsing
		Expand-Archive "$env:TEMP\$zip" -DestinationPath $LibDir -Force
		Remove-Item "$env:TEMP\$zip"
	}
	$env:OPENTUI_LIB_DIR = $LibDir
	cargo build --release -p harmus-tui
	if ($?) {
		Say "harmus-tui built (OpenTUI interface)."
	} else {
		Say "harmus-tui build failed — continuing without the TUI (harmus ask still works)."
	}
}
Pop-Location
Pop-Location

# --- 6. install ------------------------------------------------------------
Say "installing binaries into $BinDir…"
New-Item -ItemType Directory -Force -Path $BinDir | Out-Null
Copy-Item (Join-Path $SrcDir "crates\target\release\harmus-core.exe") $BinDir -Force
if (Test-Path (Join-Path $SrcDir "crates\target\release\harmus-tui.exe")) {
	Copy-Item (Join-Path $SrcDir "crates\target\release\harmus-tui.exe") $BinDir -Force
}

# The `harmus` launcher: Bun runs the TypeScript CLI from the checkout.
$launcher = Join-Path $BinDir "harmus.cmd"
@"
@echo off
rem Harmus CLI launcher — created by install.ps1
set HARMUS_BIN_DIR=$BinDir
set HARMUS_REPO_DIR=$SrcDir
bun "$SrcDir\packages\harmus\src\bin.ts" %*
"@ | Set-Content $launcher -Encoding ASCII

# --- 7. PATH ---------------------------------------------------------------
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($userPath -notlike "*$BinDir*") {
	[Environment]::SetEnvironmentVariable("Path", "$BinDir;" + $userPath, "User")
	Say "added $BinDir to your user PATH (open a new terminal to pick it up)."
}

# --- 8. done ---------------------------------------------------------------
Say "installed."
Write-Host ""
Write-Host "  harmus      $launcher"
Write-Host "  harmus-core $BinDir\harmus-core.exe"
if (Test-Path (Join-Path $BinDir "harmus-tui.exe")) { Write-Host "  harmus-tui  $BinDir\harmus-tui.exe (OpenTUI interface)" }
Write-Host ""
Write-Host "next steps:"
Write-Host "  1. harmus models            # pick a model (API key or local runtime)"
Write-Host "  2. harmus init              # scaffold .harmus, harmus.md, .harmusignore"
Write-Host "  3. harmus                   # the interactive TUI — or harmus ask '...'"
Write-Host "  docs: docs\ in the repo · https://github.com/$Repo"
Write-Host ""
Say "Harmus — by Carendil"
