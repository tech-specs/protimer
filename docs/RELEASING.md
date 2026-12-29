# Releasing ProTimer

Maintainer checklist. Releases are tag-driven and land as **drafts** — a
human always reviews and clicks Publish.

## 1. Bump the version and changelog

Keep these identical:

- `crates/protimer-app/tauri.conf.json` → `"version"` (the tag is checked
  against this one)
- `Cargo.toml` (workspace) → `[workspace.package] version`, then run
  `cargo check --workspace` to update `Cargo.lock`
- `ui/package.json` and `ui/package-lock.json` →
  `cd ui && npm version X.Y.Z --no-git-tag-version`

Add a section for the version to `CHANGELOG.md`, including known limitations.
Land it all on `main` via a PR like any other change.

Then run the `Release` workflow by hand on `main` (**Actions → Release → Run
workflow**). This dry run builds every bundle without creating a release, so
packaging problems show up before the tag exists.

## 2. Tag and push

```sh
git switch main && git pull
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
| Offline MSI (embedded WebView2) | 300 MB | 350 MB |

The offline MSI is almost entirely Microsoft's WebView2 runtime (about 280 MB
in December 2026; the app itself is about 6 MB), so its size follows Microsoft's
releases. Growth in ProTimer shows up in the standard installers.

Warnings fire above target; treat a new warning as a regression to explain
in the release notes or fix before publishing.

## 4. Linux compatibility floor (enforced)

The AppImage bundles the build machine's libraries, so it needs at least that
machine's glibc. The Linux job is therefore pinned to `ubuntu-22.04` rather
than `ubuntu-latest`, and the build fails if the AppImage needs glibc newer
than 2.35.

GitHub is retiring the `ubuntu-22.04` image, with April 2027 as the reported
end date. When it goes, move to `ubuntu-24.04`, raise the limit in
`release.yml`, and update the table in `INSTALL.md`: that drops the AppImage
for Ubuntu 22.04 and Debian 12.

## 5. Review and publish

- Download at least one asset per OS from the draft and smoke-test it
  (launch, load a project, open an output, arm Show Mode).
- Check `SHA256SUMS.txt` covers every asset.
- Paste the version's `CHANGELOG.md` section above the download table in the
  draft notes, then **Publish**.

If the draft is bad, delete the draft and the tag, fix `main`, and tag again.
Once a release is published, never move its tag; ship a new patch version.

## Not yet automated

- **Code signing / notarization** (Windows Authenticode, Apple Developer ID)
  — planned; until then INSTALL.md documents the unsigned-app prompts.
- Auto-updater — deliberately absent: show machines must never self-update
  mid-season. Operators update by installing the next release.
