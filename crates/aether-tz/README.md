# `aether-tz`

Zero-dependency universal Windows time-zone abbreviation resolver and locale-aware clock formatter, extracted from [AetherRS](../../README.md).

## Features
- **Zero external dependencies** (`std` only) and zero runtime overhead.
- Maps canonical Windows `TimeZoneKeyName` strings (`GetDynamicTimeZoneInformation`), DST flags, user locale, and ISO-2 Geo region into clean worldwide labels (`WIB`/`WITA`/`WIT`, `ICT`, `SGT`, `MYT`, `JST`, `KST`, `EST`/`EDT`, `PST`/`PDT`, `GMT`/`BST`, `CET`/`CEST`, `IST`, etc.) with clean `UTC±H` fallback.
- Parses Windows `LOCALE_STIMEFORMAT` and formats System, 24-hour, or 12-hour clocks with optional seconds.

## Usage

```rust
use aether_tz::{ClockFormat, TzLabelMode, format_time, tz_label};

let tz = tz_label("Tokyo Standard Time", false, 540, "ja-JP", "JP", TzLabelMode::Auto);
assert_eq!(tz, "JST");

let clock = format_time(14, 5, 9, ClockFormat::Hour24, false, true, ":");
assert_eq!(clock, "14:05");
```
