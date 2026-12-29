# Third-party notices

Parts of HardOut are adapted from other people's open source work. Each
adapted source file names its origin and links to it. Libraries that HardOut
uses unmodified are listed in `Cargo.lock` and `ui/package-lock.json`.

## ProTimer, by Srdjan Kotarlic

<https://github.com/srdjankotarlic/protimer>, at commit
`ce2daafa75589d20635a2c89bf0866a2952cdc52`

ProTimer is a separate, actively developed stage timer. HardOut is not
affiliated with it or endorsed by its author. From it, HardOut has:

| In HardOut | From ProTimer | How |
|---|---|---|
| `crates/hardout-core/src/alerts.rs`: when the end-of-time bell rings | `timer-alerts.js` and its tests | Rewritten in Rust |
| `crates/hardout-persist/src/csv_io.rs`: telling separators apart in pasted rows, and the title, duration, notes order | `parseRundownCSV` in `controller.html` | Rewritten in Rust |
| `ui/src/operator/Operator.svelte`: pasting rows anywhere in the window (`onPaste`) | the `paste` handler in `controller.html` | Adapted |

The browser output for OBS (`crates/hardout-server/src/output.rs` and
`ui/src/output/`) is inspired by ProTimer's, but shares no code with it.

Used under the MIT License:

> MIT License
>
> Copyright (c) 2026 Srdjan Kotarlic
>
> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the "Software"), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all
> copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
> IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
> AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
> SOFTWARE.
