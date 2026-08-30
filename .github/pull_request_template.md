## What changed

<!-- Describe the change clearly and concisely. -->

## Why

<!-- Explain the motivation. Link the relevant issue with "Closes #N" if applicable. -->

## How it was verified

<!-- Check every item you ran locally before opening this PR. -->

- [ ] `cargo test --workspace`
- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cd ui && npm test`
- [ ] `cd ui && npx svelte-check --tsconfig ./tsconfig.json`

## Checklist

- [ ] One logical change per PR — if you spotted something else worth fixing, it lives in its own PR.
- [ ] Wire fixtures and `ui/src/lib/types.ts` updated if the public wire format changed (see `CONTRIBUTING.md`).
