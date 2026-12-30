# Calculations

Calculating, for Calculator, the Start menu and Fast Search.

| File | What it holds |
| --- | --- |
| `calc_engine.rs` | numbers, units, dates and number systems, without anything of Windows |
| `calc_fx.rs` | exchange rates, fetched when somebody asks for a currency |

## What must stay as it is

- The engine has no windows, no files and no internet, so it can be tested alone.
