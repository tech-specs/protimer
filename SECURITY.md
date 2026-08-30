# Security Policy

## Reporting a vulnerability

Please **do not** file a public GitHub issue for security vulnerabilities.

Report vulnerabilities privately through
[GitHub Security Advisories](https://github.com/tech-specs/protimer/security/advisories/new).
We will acknowledge your report within a few business days and work with you
on a coordinated disclosure timeline.

## Threat model

ProTimer is an **offline-first** desktop application. Understanding what it
does and does not expose helps you assess risk:

| Surface | Default | Notes |
|---|---|---|
| LAN remote control | **Off** | Must be explicitly enabled in settings. Listens only on the local network. |
| OSC output | **Off** | Must be explicitly enabled in settings. |
| Remote commands | Allow-listed | All inbound remote control messages are validated against `RemoteCommandV1`; unrecognised messages are rejected. |
| OSC transport | Unauthenticated UDP | OSC is intentionally unauthenticated — it follows the standard OSC protocol and relies on **network isolation** (a dedicated show VLAN or point-to-point link) for security. Do not expose the OSC port to untrusted networks. |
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
