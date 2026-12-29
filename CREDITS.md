# Credits and thanks

ProTimer has to be right on time, every time, in front of a live audience. That trust starts well below our own code. Thank you to everyone who built, tested and maintains the projects here.

## App and interface

| Project | People | License | What it gives us |
|---|---|---|---|
| [Tauri](https://github.com/tauri-apps/tauri) | Tauri Programme within The Commons Conservancy and contributors | Apache-2.0 OR MIT | Desktop shell, system webview, dialogs and single-instance handling |
| [Svelte, svelte-check and the Svelte Vite plugin](https://github.com/sveltejs/svelte) | Rich Harris, Svelte contributors | MIT | User interface |
| [Vite](https://github.com/vitejs/vite) | Evan You, VoidZero Inc. and contributors | MIT | Dev server and bundler |
| [TypeScript](https://github.com/microsoft/TypeScript) | Microsoft and contributors | Apache-2.0 | Type safety in the UI |

## Core and networking

| Project | People | License | What it gives us |
|---|---|---|---|
| [Rust and Cargo](https://github.com/rust-lang/rust) | the Rust Project and contributors | MIT OR Apache-2.0 | Language and toolchain |
| [Tokio](https://github.com/tokio-rs/tokio) | Carl Lerche, Tokio contributors | MIT | Async runtime |
| [axum](https://github.com/tokio-rs/axum) | David Pedersen, axum contributors | MIT | HTTP and WebSocket server |
| [rosc](https://github.com/klingtnet/rosc) | Andreas Linz and contributors | MIT OR Apache-2.0 | Open Sound Control messages |
| [chrono](https://github.com/chronotope/chrono) | Kang Seonghoon and contributors | MIT OR Apache-2.0 | Dates and times |
| [Serde and serde_json](https://github.com/serde-rs/serde) | David Tolnay, Erick Tryzelaar and contributors | MIT OR Apache-2.0 | Wire format and saved files |
| [csv](https://github.com/BurntSushi/rust-csv) | Andrew Gallant | Unlicense OR MIT | CSV import and export |
| [zip](https://github.com/zip-rs/zip2) | Chris Hennick and contributors | MIT | The saved file container |
| [uuid](https://github.com/uuid-rs/uuid) | Ashley Mannix and contributors | Apache-2.0 OR MIT | Identifiers |
| [local-ip-address](https://github.com/LeoBorai/local-ip-address) | Leo Borai and contributors | MIT OR Apache-2.0 | Finding the address to share on the local network |
| [dirs](https://codeberg.org/dirs/dirs-rs) | Simon Ochsenreither (soc) and contributors | MIT OR Apache-2.0 | Platform config and data folders |
| [thiserror](https://github.com/dtolnay/thiserror) | David Tolnay | MIT OR Apache-2.0 | Clear error types |

## Tests

| Project | People | License | What it gives us |
|---|---|---|---|
| [Vitest](https://github.com/vitest-dev/vitest) | Anthony Fu and contributors | MIT | UI tests |
| [proptest](https://github.com/proptest-rs/proptest) | Jason Lingle and contributors | MIT OR Apache-2.0 | Property-based tests |
| [tokio-tungstenite](https://github.com/snapview/tokio-tungstenite) | Daniel Abramov, Alexey Galakhov and contributors | MIT | WebSocket tests |
| [futures-util](https://github.com/rust-lang/futures-rs) | the Rust Project and contributors | MIT OR Apache-2.0 | Async test helpers |
| [tempfile](https://github.com/Stebalien/tempfile) | Steven Allen and contributors | MIT OR Apache-2.0 | Temporary files in tests |

## Standards and automation

- **[Open Sound Control](https://opensoundcontrol.stanford.edu/)**, from Matt Wright and Adrian Freed at CNMAT, UC Berkeley. It still lets show gear from different makers talk to each other.
- **[dtolnay/rust-toolchain](https://github.com/dtolnay/rust-toolchain)**, **[Swatinem/rust-cache](https://github.com/Swatinem/rust-cache)** and **[softprops/action-gh-release](https://github.com/softprops/action-gh-release)**, which keep our builds and releases moving.

`Cargo.lock` and the UI lockfile list several hundred more packages. To the maintainers of every one of them: thank you.

## Licenses

Each project stays under its own license. The license column is a summary; the text shipped by each project is what counts. ProTimer itself is MIT; see [LICENSE](LICENSE).

## Spotted a gap?

If your work is in here and we missed you, got your name wrong, or listed the wrong license, please open an issue or a pull request. We want to get this right.
