# Link-cleaning data

These JSON files are compiled into the crate with `include_str!` and parsed once, when the
cleaner is built.

| File | Source | Licence |
| --- | --- | --- |
| `clean-urls.json` | Brave, `brave-lists/clean-urls.json` in `brave/adblock-lists`, copied unmodified | MPL-2.0 |
| `debounce.json` | Brave, `brave-lists/debounce.json` in `brave/adblock-lists`, copied unmodified | MPL-2.0 |
| `general-params.json` | Mercury, written for this crate | PolyForm Noncommercial 1.0.0 |
| `copy-clean.json` | Mercury, written for this crate | PolyForm Noncommercial 1.0.0 |

`REUSE.toml` and `THIRD-PARTY-NOTICES.md` at the repository root record the licences.

`general-params.json` holds tracking parameters that apply on every site. `copy-clean.json` holds
parameters removed only when a link is copied, never when it is opened.
