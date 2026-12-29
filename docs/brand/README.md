# HardOut brand assets

The HardOut mark is a bold H. Its rising crossbar moves toward a taller vertical
bar, which represents a hard out: the fixed time at which a show must end.
The initial H in the wordmark repeats the same rising crossbar. The same mark
is intended for HardOut and its companion show apps.

## Files

| File | Use |
| --- | --- |
| [hardout-horizontal-light.svg](hardout-horizontal-light.svg) | Horizontal lockup for white and other light backgrounds |
| [hardout-horizontal-dark.svg](hardout-horizontal-dark.svg) | Horizontal lockup for dark backgrounds |
| [hardout-icon.svg](hardout-icon.svg) | Standalone app icon and favicon |
| [hardout-icon-macos.svg](hardout-icon-macos.svg) | The app icon with the margin macOS expects; source for `icon.icns` only |
| [hardout-mark-mono.svg](hardout-mark-mono.svg) | One-color mark for print, stamps, and small sizes; change its fill to white or another single color as needed |

All wordmark lettering is converted to vector paths. The lockups and one-color
mark have transparent backgrounds.

## Regenerating the app icons

The files in `crates/hardout-app/icons` are generated from the two icon SVGs.
From the repository root, with `tauri-cli` installed:

```sh
cargo tauri icon docs/brand/hardout-icon.svg -o /tmp/icons
cargo tauri icon docs/brand/hardout-icon-macos.svg -o /tmp/icons-macos
cp /tmp/icons/{32x32.png,128x128.png,128x128@2x.png,icon.png,icon.ico} crates/hardout-app/icons/
cp /tmp/icons-macos/icon.icns crates/hardout-app/icons/
```

## Usage

- Write the product name as **HardOut**.
- Preserve the proportions of each asset. Do not stretch, rotate, or add effects.
- Leave clear space around the logo of at least one quarter of the mark's height.
- Use the mark or app icon at 16 px and above. Use the horizontal lockup at
  120 px wide and above so the wordmark remains readable.
- For companion apps, keep the same mark and place the companion app's name after
  or below the HardOut lockup.
- Keep green, amber, and red for timer and show status. They are not brand colors.

## Colors

| Name | Hex | Use |
| --- | --- | --- |
| Sky | `#38BDF8` | App accent, app icon background, and accent on dark backgrounds |
| Deep blue | `#0369A1` | Accent on light backgrounds |
| Night | `#0D1117` | Dark backgrounds, text on light backgrounds, and the mark inside the app icon |
| Mist | `#E6EDF3` | Primary artwork and text on dark backgrounds |

Sky, Night, and Mist match the application's interface colors.

## Typography

The wordmark is based on **Funnel Display** (weight 700), with a customized
initial H. Funnel Display is licensed under the SIL Open Font License 1.1, which
permits creating logo artwork from the font.
Copyright 2023 The Funnel Display Project Authors
(https://github.com/Dicotype/Funnel).
No font file is embedded in these assets.
