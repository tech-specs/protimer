#!/usr/bin/env bash
# Idempotent Cloud Agent setup for ProTimer (Rust + Tauri 2 + Svelte/Vite).
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

# --- System dependencies -------------------------------------------------
# Tauri's Linux webview needs the WebKitGTK/GTK development headers. Run
# non-interactively and keep existing conffiles so a packaged conffile prompt
# (e.g. fuse3's /etc/fuse.conf) cannot hang an unattended install.
export DEBIAN_FRONTEND=noninteractive
sudo apt-get update -y
sudo apt-get install -y --no-install-recommends \
  -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold \
  libwebkit2gtk-4.1-dev \
  libgtk-3-dev \
  libayatana-appindicator3-dev \
  librsvg2-dev

# --- Rust toolchain ------------------------------------------------------
# The dependency graph pulls crates that require the `edition2024` Cargo
# feature (stabilized in Rust 1.85), so pin the default toolchain to stable
# rather than whatever older version the base image ships.
if ! command -v rustup >/dev/null 2>&1; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
  # shellcheck disable=SC1091
  source "$HOME/.cargo/env"
fi
rustup toolchain install stable --profile minimal --component rustfmt --component clippy
rustup default stable

# --- Frontend ------------------------------------------------------------
# Install locked JS deps and produce ui/dist (used by release builds and the
# bundled app; debug builds load the Vite dev server started in `terminals`).
cd ui
npm ci
npm run build
cd ..

# --- Warm the Rust build cache ------------------------------------------
cargo fetch

echo "ProTimer environment setup complete."
