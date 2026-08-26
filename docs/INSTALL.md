# Installing ProTimer

Grab the file for your platform from the
[latest release](https://github.com/tech-specs/protimer/releases/latest).
Every release ships a `SHA256SUMS.txt` you can verify downloads against:

```sh
# Linux
sha256sum -c --ignore-missing SHA256SUMS.txt
# macOS
shasum -a 256 -c --ignore-missing SHA256SUMS.txt
```

```powershell
# Windows (PowerShell) — compare against the matching line in SHA256SUMS.txt
Get-FileHash .\ProTimer_<version>_x64.msi -Algorithm SHA256
```

> **Unsigned builds.** ProTimer releases are not yet code-signed, so each OS
> shows a one-time warning for software from an unidentified developer. The
> sections below include the exact click-through. Code signing is planned.

## Windows 10 / 11

| File | When to use it |
|---|---|
| `ProTimer_<version>_x64.msi` | Standard install. Downloads Microsoft WebView2 on first install if the machine doesn't have it (needs internet once). |
| `ProTimer_<version>_x64-setup.exe` | Same app, NSIS installer — per-user install, no admin rights needed. |
| `ProTimer_<version>_x64_offline.msi` | **Air-gapped show machines.** The full WebView2 runtime is embedded — installs with no internet at all. Bigger download, same app. |

SmartScreen will interpose on first run: click **More info → Run anyway**.

## macOS 10.15+ (Intel and Apple Silicon)

`ProTimer_<version>_universal.dmg` — one universal binary for both CPU
families. Drag ProTimer to Applications, then **right-click → Open** the
first time (double-clicking an unsigned app is blocked by Gatekeeper).
If macOS still refuses, clear the quarantine flag:

```sh
xattr -d com.apple.quarantine /Applications/ProTimer.app
```

## Linux

| File | Install |
|---|---|
| `ProTimer_<version>_amd64.deb` | `sudo apt install ./ProTimer_<version>_amd64.deb` |
| `ProTimer_<version>_x86_64.rpm` | `sudo dnf install ./ProTimer_<version>_x86_64.rpm` |
| `ProTimer_<version>_amd64.AppImage` | `chmod +x ProTimer_*.AppImage && ./ProTimer_*.AppImage` |

The deb/rpm declare their dependencies (`libwebkit2gtk-4.1-0`, `libgtk-3-0`)
and the package manager installs them; the AppImage bundles everything.

## Show-machine notes

- ProTimer is fully offline: no account, no cloud, no update phone-home.
  LAN remote control and OSC are **off by default** and bind only when the
  operator starts them.
- While **Show Mode** is armed the app inhibits system/display sleep
  (systemd-inhibit / caffeinate / SetThreadExecutionState). Still disable
  OS-level "install updates and restart" policies on show machines.
- For rebooting rack machines, `PROTIMER_AUTO_OPEN=1` re-opens all
  configured outputs at launch and `PROTIMER_LAN_PORT=<port>` auto-starts
  the LAN remote.
