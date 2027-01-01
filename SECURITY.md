# Security Policy

## Reporting a vulnerability

Please **do not** file a public GitHub issue for security vulnerabilities.

Report vulnerabilities privately through
[GitHub private vulnerability reporting](https://github.com/tech-specs/hardout/security/advisories/new).

Do not email maintainers directly.

## Threat model

HardOut is an **offline-first** desktop application. Understanding what it
does and does not expose helps you assess risk:

| Surface | Default | Notes |
|---|---|---|
| LAN remote control (HTTP/WS) | **Off** | Must be explicitly started by the operator. When started it binds `0.0.0.0` on the chosen port — every interface the machine can be reached on, not only a "local" one — so run it on an isolated show network. HTTP/WS require a PIN of at least 6 digits unless the operator explicitly allows open access. Failed PIN attempts are limited per source address. Commands sent by web pages from another site are refused. **The PIN is not encryption.** Traffic is plain HTTP on the LAN, so the venue network must be closed. |
| OSC control (inbound) | **Off** | Independently enabled. HardOut *listens* for OSC from Bitfocus Companion, Stream Deck, and similar; it does not send OSC. When opted in it binds only the address the operator chose. |
| Remote commands | Allow-listed | All inbound remote control messages are validated against `RemoteCommandV1`; unrecognised messages are rejected. |
| OSC transport | Unauthenticated UDP | OSC over UDP cannot carry a PIN. It follows the standard OSC protocol and relies on **network isolation** (a dedicated show VLAN or point-to-point link) for security. Inbound OSC still passes through the same `RemoteCommandV1` allowlist and bounds checks as HTTP/WS. Do not expose the OSC port to untrusted networks. |
| Internet connectivity | None | The app makes no outbound network requests. There is no telemetry, update check, or cloud sync. |

Vulnerabilities that are most relevant to this threat model:

- Malformed input arriving over the LAN remote or OSC interfaces that can
  crash the process or escape intended boundaries.
- Path traversal or privilege escalation via file import/export (CSV, project
  files).
- Code execution via malicious project files loaded by operators.

Out-of-scope reports:

- Attacks that require physical access to the operator's machine.
- Denial-of-service on an intentionally exposed OSC port — this is a known
  and accepted trade-off of the unauthenticated UDP design.
- Capture of a PIN on a venue LAN that is not isolated. The PIN travels in
  plaintext HTTP headers and WebSocket frames; it is a casual-access gate,
  not a substitute for a closed network.

## Known dependency risk

The Linux GTK stack pulled in by Tauri v2 currently depends on `glib` 0.18.5
([RUSTSEC-2024-0429](https://rustsec.org/advisories/RUSTSEC-2024-0429)). The
fix is in `glib` 0.20, which is not reachable from the gtk 0.18 series Tauri
v2 uses. This is accepted until a Tauri release moves off that stack. The
issue is use-after-free in `VariantStrIter` if an iterator is used after the
parent `Variant` is dropped; HardOut does not call that API directly.
