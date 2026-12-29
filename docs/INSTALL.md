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
| `ProTimer_<version>_x64_offline.msi` | **Air-gapped show machines.** The full WebView2 runtime is embedded — installs with no internet at all. Bigger download (about 290 MB), same app. |

SmartScreen will interpose on first run: click **More info → Run anyway**.

## macOS 10.15+ (Intel and Apple Silicon)

`ProTimer_<version>_universal.dmg` — one universal binary for both CPU
families. Drag ProTimer to Applications and open it. macOS blocks an unsigned
app the first time; allow it once:

- **macOS 15 or later:** open **System Settings → Privacy & Security**, scroll
  to the message about ProTimer and click **Open Anyway**.
- **macOS 14 or earlier:** right-click ProTimer in Applications and choose
  **Open**.

If macOS still refuses, clear the quarantine flag:

```sh
xattr -dr com.apple.quarantine /Applications/ProTimer.app
```

## Linux

| File | Install |
|---|---|
| `ProTimer_<version>_amd64.deb` | `sudo apt install ./ProTimer_<version>_amd64.deb` |
| `ProTimer_<version>_x86_64.rpm` | `sudo dnf install ./ProTimer_<version>_x86_64.rpm` |
| `ProTimer_<version>_amd64.AppImage` | `chmod +x ProTimer_*.AppImage && ./ProTimer_*.AppImage` |

The deb/rpm declare their dependencies (`libwebkit2gtk-4.1-0`, `libgtk-3-0`)
and the package manager installs them; the AppImage bundles everything
except glibc.

| Package | Works on |
|---|---|
| deb | Ubuntu 22.04 or later, Debian 12 or later |
| rpm | Fedora; RHEL 10 and its clones with EPEL enabled |
| AppImage | Any x86-64 distribution with glibc 2.35 or later (`ldd --version`) |

RHEL 9 is not supported: it has neither WebKitGTK 4.1 nor a recent enough
glibc.

## Show-machine notes

- ProTimer is fully offline: no account, no cloud, no update phone-home.
  LAN remote control and OSC are **off by default** and bind only when the
  operator starts them.
- While **Show Mode** is armed the app inhibits system/display sleep
  (systemd-inhibit / caffeinate / SetThreadExecutionState). Still disable
  OS-level "install updates and restart" policies on show machines.
- If the operator console is closed while an output is open, the output keeps
  running. Launch ProTimer again to get the console back.
- For unattended machines, `PROTIMER_LAN_PORT=<port>` starts the LAN remote at
  launch (see [REMOTE_CONTROL.md](REMOTE_CONTROL.md)) and
  `PROTIMER_AUTO_OPEN=1` opens the default project's output. The last project
  is not reloaded: after a reboot, open the show file or accept the recovery
  prompt.
