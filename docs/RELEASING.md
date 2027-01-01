# Releasing HardOut

Maintainer checklist. Releases are tag-driven and land as **drafts** — a
human always reviews and clicks Publish.

## 1. Bump the version and changelog

Keep these identical:

- `crates/hardout-app/tauri.conf.json` → `"version"` (the tag is checked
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
| Linux | `HardOut_<v>_amd64.deb`, `HardOut_<v>_x86_64.rpm`, `HardOut_<v>_amd64.AppImage` |
| Windows | `HardOut_<v>_x64.msi`, `HardOut_<v>_x64-setup.exe`, `HardOut_<v>_x64_offline.msi` (WebView2 embedded) |
| macOS | `HardOut_<v>_universal.dmg` (Intel + Apple Silicon) |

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
releases. Growth in HardOut shows up in the standard installers.

Warnings fire above target; treat a new warning as a regression to explain
in the release notes or fix before publishing.

## 4. Linux compatibility floor

The AppImage bundles libraries from the build machine, including
**WebKitGTK 4.1** (`libwebkit2gtk-4.1.so.0`, JavaScriptCore, and
WebKitWebProcess), so it needs at least that machine's glibc. Linux **deb,
rpm and AppImage** jobs should:

- run on `ubuntu-22.04`, not `ubuntu-latest`
- pin the Rust toolchain to a version (not the floating `stable` channel)
- fail if `objdump -T` shows any Linux binary requiring a GLIBC symbol
  newer than **2.35** (see `.github/scripts/check-glibc-floor.sh`)

The runner is already `ubuntu-22.04` and the AppImage glibc check is in
place. Pinning the Rust toolchain (today `release.yml` still uses floating
`stable`) and scanning the deb and rpm as well as the AppImage are pending
the PT-8 workflow patch.

deb and rpm take WebKitGTK 4.1 from the OS. Document that, and that the
AppImage bundles it, in `docs/INSTALL.md`.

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
