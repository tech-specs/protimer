# Security Policy

## Reporting a vulnerability

Please **do not** file a public GitHub issue for security vulnerabilities.

Report vulnerabilities privately through
[GitHub Security Advisories](https://github.com/tech-specs/hardout/security/advisories/new).
We will acknowledge your report within a few business days and work with you
on a coordinated disclosure timeline.

## Threat model

HardOut is an **offline-first** desktop application. Understanding what it
does and does not expose helps you assess risk:

| Surface | Default | Notes |
|---|---|---|
| LAN remote control (HTTP/WS) | **Off** | Must be explicitly started by the operator. When started it binds `0.0.0.0` on the chosen port — every interface the machine can be reached on, not only a "local" one — so run it on an isolated show network. An optional PIN gates HTTP and WebSocket clients; without one, anyone who can reach the port has full show control (the Show Mode preflight warns about this). An optional crew PIN opens only the read-only pages: the crew page and the browser output, with segment titles, presenters, times, stage messages and layouts, never notes or commands. An optional lead PIN opens those and one thing more: asking to shorten or drop upcoming segments, which the operator must accept unless the show is set to apply it at once. The name on such a request is what the sender typed; only the role is certain. After ten different wrong PINs within a minute, an address is refused until the minute is over; OSC has no PIN and no such limit. The browser output takes its PIN from the part of the address after `#`, so treat that address like the PIN itself. Commands sent by web pages from another site are refused. Traffic is unencrypted. |
| OSC control (inbound) | **Off** | Independently enabled. HardOut *listens* for OSC from Bitfocus Companion, Stream Deck, and similar; it does not send OSC. |
| Remote commands | Allow-listed | Everything that runs the show, over HTTP, WebSocket or OSC, is validated against `RemoteCommandV1`; unrecognised messages are rejected. The show lead's page has its own two endpoints, which take only a list of cuts, need the lead or control PIN, and can only shorten or drop segments that have not started. |
| OSC transport | Unauthenticated UDP | OSC is intentionally unauthenticated — it follows the standard OSC protocol and relies on **network isolation** (a dedicated show VLAN or point-to-point link) for security. Inbound OSC still passes through the same `RemoteCommandV1` allowlist and bounds checks as HTTP/WS. Do not expose the OSC port to untrusted networks. |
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
