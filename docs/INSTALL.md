# Installing HardOut

Grab the file for your platform from the
[latest release](https://github.com/tech-specs/hardout/releases/latest).
Every release ships a `SHA256SUMS.txt` you can verify downloads against:

```sh
# Linux
sha256sum -c --ignore-missing SHA256SUMS.txt
# macOS
shasum -a 256 -c --ignore-missing SHA256SUMS.txt
```

```powershell
# Windows (PowerShell) — compare against the matching line in SHA256SUMS.txt
Get-FileHash .\HardOut_<version>_x64.msi -Algorithm SHA256
```

> **Unsigned builds.** HardOut releases are not yet code-signed, so each OS
> shows a one-time warning for software from an unidentified developer. The
> sections below include the exact click-through. Code signing is planned.

## Windows 10 / 11

| File | When to use it |
|---|---|
| `HardOut_<version>_x64.msi` | Standard install. Downloads Microsoft WebView2 on first install if the machine doesn't have it (needs internet once). |
| `HardOut_<version>_x64-setup.exe` | Same app, NSIS installer — per-user install, no admin rights needed. |
| `HardOut_<version>_x64_offline.msi` | **Air-gapped show machines.** The full WebView2 runtime is embedded — installs with no internet at all. Bigger download (about 290 MB), same app. |

SmartScreen will interpose on first run: click **More info → Run anyway**.

## macOS 10.15+ (Intel and Apple Silicon)

`HardOut_<version>_universal.dmg` — one universal binary for both CPU
families. Drag HardOut to Applications and open it. macOS blocks an unsigned
app the first time; allow it once:

- **macOS 15 or later:** open **System Settings → Privacy & Security**, scroll
  to the message about HardOut and click **Open Anyway**.
- **macOS 14 or earlier:** right-click HardOut in Applications and choose
  **Open**.

If macOS still refuses, clear the quarantine flag:

```sh
xattr -dr com.apple.quarantine /Applications/HardOut.app
```

## Linux

Every Linux build of HardOut is a GTK 3 + **WebKitGTK 4.1** app. At runtime
you need:

- **glibc 2.35** or later (Ubuntu 22.04, Debian 12, or newer). Check with
  `ldd --version`.
- **WebKitGTK 4.1** — the shared library `libwebkit2gtk-4.1-0` on
  Debian/Ubuntu, `webkit2gtk4.1` on Fedora. The binary is linked against
  `libwebkit2gtk-4.1.so.0`; without it the process will not start.

| File | Install |
|---|---|
| `HardOut_<version>_amd64.deb` | `sudo apt install ./HardOut_<version>_amd64.deb` |
| `HardOut_<version>_x86_64.rpm` | `sudo dnf install ./HardOut_<version>_x86_64.rpm` |
| `HardOut_<version>_amd64.AppImage` | `chmod +x HardOut_*.AppImage && ./HardOut_*.AppImage` |

The deb and rpm declare `libwebkit2gtk-4.1-0` / `webkit2gtk4.1` and
`libgtk-3-0`, so the package manager installs WebKitGTK 4.1. The AppImage
bundles most other libraries but **not** glibc and **not** WebKitGTK 4.1 —
install the WebKitGTK 4.1 package from your distro before running it.

| Package | Works on |
|---|---|
| deb | Ubuntu 22.04 or later, Debian 12 or later |
| rpm | Fedora; RHEL 10 and its clones with EPEL enabled |
| AppImage | Any x86-64 distribution with glibc 2.35 or later **and** WebKitGTK 4.1 |

RHEL 9 is not supported: it has neither WebKitGTK 4.1 nor a recent enough
glibc.

## Show-machine notes

- HardOut is fully offline: no account, no cloud, no update phone-home.
  LAN remote control and OSC are **off by default** and bind only when the
  operator starts them.
- While **Show Mode** is armed the app inhibits system/display sleep
  (systemd-inhibit / caffeinate / SetThreadExecutionState). Still disable
  OS-level "install updates and restart" policies on show machines.
- If the operator console is closed while an output is open, the output keeps
  running. Launch HardOut again to get the console back.
- For unattended machines, `HARDOUT_LAN_PORT=<port>` starts the LAN remote at
  launch only with `HARDOUT_LAN_AUTOSTART=1` (or the operator-console
  approval) and a PIN of at least 6 digits, or `HARDOUT_LAN_ALLOW_OPEN=1`
  (see [REMOTE_CONTROL.md](REMOTE_CONTROL.md)). `HARDOUT_AUTO_OPEN=1` opens
  the default project's output. The last project is not reloaded: after a
  reboot, open the show file or accept the recovery prompt. The PIN is not
  encryption; keep the venue network closed.
