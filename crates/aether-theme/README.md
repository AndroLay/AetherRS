# `aether-theme`

Zero-dependency wallpaper dominant-color extractor and adaptive UI accent harmonizer, extracted from [AetherRS](../../README.md).

## Features
- **0 heap allocations & 0 external dependencies** — extracts the dominant chromatic hue from a downscaled premultiplied BGRA wallpaper buffer in `<0.1 ms` using a 12-bin hue histogram.
- Returns `None` on neutral/monochrome images so apps can cleanly fall back to the OS accent color.
- Harmonizes any raw color into accessible dark/light UI accents and guarantees readable text contrast (`contrast_on_accent`).

## Usage

```rust
use aether_theme::{contrast_on_accent, dominant_wallpaper_rgb, harmonize_accent};

let bgra = [235u8, 120, 30, 255].repeat(64);
if let Some((r, g, b)) = dominant_wallpaper_rgb(&bgra, (0, 0, 0)) {
    let accent = harmonize_accent(r, g, b, true);
    let ink = contrast_on_accent(accent.0, accent.1, accent.2);
    assert_eq!(ink, (0, 0, 0));
}
```
