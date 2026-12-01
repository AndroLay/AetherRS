# `aether-ical`

Zero-dependency RFC 5545 iCalendar (`.ics`) parser and meeting-link extractor, extracted from [AetherRS](../../README.md).

## Features
- **Zero external dependencies** (`std` only) — compatible with Google Calendar, Microsoft Outlook / Microsoft 365, Apple iCloud, Fastmail, Nextcloud, and local `.ics` files.
- Handles RFC 5545 line unfolding, text unescaping, all-day events, UTC-to-local conversion, basic recurring `RRULE` (`DAILY` / `WEEKLY` / `MONTHLY`), and automatic extraction of Google Meet / Microsoft Teams / Zoom / Webex meeting links.
- Provides fast date lookup (`events_on_date`) and upcoming countdown queries (`next_upcoming`, `format_countdown`).
