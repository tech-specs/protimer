# Contributing to ProTimer

Thanks for taking an interest in ProTimer. This document covers everything
you need to build, run, and test the project locally.

## Prerequisites

| Tool | Version |
|---|---|
| Rust | see [rust-toolchain.toml](rust-toolchain.toml) |
| Node.js | 20 or newer |
| npm | bundled with Node 20 |

**Linux only** — install the native WebKit/GTK headers before building:

```sh
sudo apt install \
  libwebkit2gtk-4.1-dev \
  libgtk-3-dev \
  libayatana-appindicator3-dev \
  librsvg2-dev
```

## Building and running

```sh
# 1. Build the UI
cd ui
npm install
npm run build
cd ..

# 2. Run the app
cargo run -p protimer-app
```

## Running the checks CI runs

All of these must pass on every PR — CI runs the same set:

```sh
# Rust tests
cargo test --workspace

# Rust formatting
cargo fmt --all -- --check

# Rust lints
cargo clippy --workspace --all-targets -- -D warnings

# UI tests, type-check
cd ui
npm test
npx svelte-check --tsconfig ./tsconfig.json
```

## Wire-fixture / golden-file rule

The integration tests in `protimer-core` use serialised wire fixtures as
golden files. If you change a public type that affects the wire format, you
**must** regenerate the goldens and update the TypeScript type definitions
to match:

```sh
UPDATE_GOLDENS=1 cargo test -p protimer-core
```

Then edit `ui/src/lib/types.ts` by hand to match any type changes.

Commit both the updated golden files and the updated `types.ts` in the same
PR.

## Architectural rules

These constraints exist to keep ProTimer reliable in live-show conditions —
please respect them:

- **`protimer-core` stays deterministic.** No filesystem access, network I/O,
  async runtimes, or Tauri dependencies are allowed inside `protimer-core`.
  Keep the timing engine pure and portable.
- **Rust is authoritative for timing, state, and validation.** The frontend
  may mirror validation rules for a better UX, but every constraint must be
  enforced in Rust first. Never rely solely on frontend validation.

## Releases

See [docs/RELEASING.md](docs/RELEASING.md) for the release process.

## Code of conduct

Be respectful. Critique code, not people.
