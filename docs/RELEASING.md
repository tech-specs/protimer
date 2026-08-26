# Releasing ProTimer

Maintainer checklist. Releases are tag-driven and land as **drafts** — a
human always reviews and clicks Publish.

## 1. Bump the version

The version lives in two places; keep them identical:

- `crates/protimer-app/tauri.conf.json` → `"version"`
- `Cargo.toml` (workspace) → `[workspace.package] version`

Commit the bump on `main` (via a PR like any other change).

## 2. Tag and push

```sh
git tag vX.Y.Z
git push origin vX.Y.Z
```

The `Release` workflow builds every bundle:

| Platform | Assets |
|---|---|
| Linux | `ProTimer_<v>_amd64.deb`, `ProTimer_<v>_x86_64.rpm`, `ProTimer_<v>_amd64.AppImage` |
| Windows | `ProTimer_<v>_x64.msi`, `ProTimer_<v>_x64-setup.exe`, `ProTimer_<v>_x64_offline.msi` (WebView2 embedded) |
| macOS | `ProTimer_<v>_universal.dmg` (Intel + Apple Silicon) |

plus `SHA256SUMS.txt`, and creates a **draft** GitHub Release with the
install matrix in the body.

`workflow_dispatch` runs the same builds and gates as a dry run (artifacts
only, no release).

## 3. Size budget (enforced — the build fails over hard limits)

| Artifact | Target | Hard fail |
|---|---:|---:|
| deb / rpm / MSI / setup.exe | 40 MB | 75 MB |
| DMG | 50 MB | 100 MB |
| AppImage | 120 MB | 175 MB |
| Offline MSI (embedded WebView2) | 175 MB | 225 MB |

Warnings fire above target; treat a new warning as a regression to explain
in the release notes or fix before publishing.

## 4. Review and publish

- Download at least one asset per OS from the draft and smoke-test it
  (launch, load a project, open an output, arm Show Mode).
- Check `SHA256SUMS.txt` covers every asset.
- Edit the draft notes (highlights since the last tag), then **Publish**.

## Not yet automated

- **Code signing / notarization** (Windows Authenticode, Apple Developer ID)
  — planned; until then INSTALL.md documents the unsigned-app prompts.
- Auto-updater — deliberately absent: show machines must never self-update
  mid-season. Operators update by installing the next release.
