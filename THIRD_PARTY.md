# Third-party components and assets

Every piece of code or asset not created for this project must be listed here
when it is added. See [docs/LICENSING.md](docs/LICENSING.md) for the policy.

## Code

| Component | Location in repo | Source (URL) | Author | License | Verified on | Notes |
|---|---|---|---|---|---|---|
| godot-rust: `godot`, `godot-core`, `godot-ffi`, `godot-macros`, `godot-codegen`, `godot-bindings`, `godot-cell`, `gdextension-api` | Cargo dependency | https://github.com/godot-rust/gdext | godot-rust contributors | MPL-2.0 | 2026-12-20 | unmodified dependency; only the web package is built from a copy of `godot-core` with one alignment changed, the change is `patch_godot_core` in `scripts/package.sh` |
| `serde`, `serde_core`, `serde_derive`, `serde_spanned` | Cargo dependency | https://crates.io | various | MIT OR Apache-2.0 | 2026-12-20 | transitive |
| `toml`, `toml_datetime`, `toml_parser`, `toml_writer` | Cargo dependency | https://crates.io | various | MIT OR Apache-2.0 | 2026-12-20 | transitive |
| `glam`, `libc`, `proc-macro2`, `quote`, `syn`, `heck`, `nanoserde`, `unicode-ident` | Cargo dependency | https://crates.io | various | MIT OR Apache-2.0 (unicode-ident also Unicode-3.0) | 2026-12-20 | transitive |
| `nanoserde-derive`, `venial`, `winnow` | Cargo dependency | https://crates.io | various | MIT | 2026-12-20 | transitive |
| `mos6502` 0.10.1 (6502 CPU core) | Cargo dependency | https://crates.io/crates/mos6502 (https://github.com/mre/mos6502) | The 6502-rs Developers | BSD-3-Clause | 2026-12-20 | unmodified dependency; runs the 6510 of the simulated board; passes Klaus Dormann's functional tests |
| `bitflags`, `log` | Cargo dependency | https://crates.io | various | MIT OR Apache-2.0 | 2026-12-20 | transitive (mos6502) |
| Godot Engine 4.8 | runtime, not in repo | https://godotengine.org | Godot Engine contributors | MIT | 2026-12-20 | editor/export templates installed separately |

Licenses of Cargo dependencies are enforced in CI by `cargo-deny` (see `deny.toml`).

## Assets (photos, textures, 3D models, sounds, fonts, documents)

| Asset | Location in repo | Source (URL) | Author | License | Verified on | Modifications |
|---|---|---|---|---|---|---|
| Diagnostic cartridge ROM (`crates/c64-hw/rom/diag.s`) and its 5x7 font (`rom/font.s`) | `crates/c64-hw/rom/` | own work | repr-comdr | MIT | 2026-12-20 | written from scratch; no Commodore or Dead Test code |
| Open KERNAL (`rom/kernal.s`) and character ROM fonts (`rom/font_lower.s`, `rom/font_gfx.s`) | `crates/c64-hw/rom/` | own work | repr-comdr | MIT | 2026-12-20 | written from scratch; replaces the Commodore KERNAL and character ROM, no Commodore code, text or glyphs |
| Board data 250469 (outline, part positions, pads, drills, net names; copper tracks, zone fills, vias in `copper.json`) derived from the KiCad replica | `game/board/250469/` (+ positions/sizes in `crates/c64-hw/data/boards/250469.toml`) | https://github.com/bwack/C64C-250469-KiCAD-Replica | bwack | CERN-OHL-1.2 | 2026-12-21 | extracted by `tools/kicad_board.py` (MIT), moved to the game's board frame; notice in `game/board/250469/LICENSE.md`. Honza approved the separate OHL folder on 2026-12-21 |
| Symbol font (20 glyphs: arrows, stars, marks) | `game/fonts/symbols.ttf` | DejaVu Sans from https://pypi.org/project/matplotlib/ 3.11.2 (https://dejavu-fonts.github.io/) | Bitstream, DejaVu contributors, Tavmjong Bah | Bitstream Vera licence + public domain changes (`game/fonts/LICENSE_DEJAVU.txt`) | 2026-12-22 | subset made with fontTools, renamed as the licence asks |
| Oak and plaster textures | `game/textures/room/` | own work, computed by `tools/room_textures.py` | repr-comdr | MIT | 2026-12-24 | no photo used |
| VIC-II colour palette (16 RGB values) | `crates/c64-hw/src/machine.rs` (`PALETTE`) | https://www.pepto.de/projects/colorvic/ | Philip "Pepto" Timmermann (measurements) | facts (measured values), no text copied | 2026-12-20 | numbers only |

## External references (not included in the repo)

Used only to compare behaviour or read facts; no code or content copied.

| Reference | URL | License | Use |
|---|---|---|---|
| VICE emulator | https://vice-emu.sourceforge.io/ | GPL-2.0+ | behaviour comparison only |
| Christian Bauer, "The MOS 6567/6569 video controller (VIC-II) and its application in the Commodore 64" (1996) | https://www.zimmers.net/cbmpics/cbm/c64/vic-ii.txt | no licence stated | facts about the chip's behaviour for `crates/c64-hw/src/vic.rs`, no text or code copied |
| Datasheets, schematics, manuals linked in the game | see `crates/c64-hw/data/docs.toml` | various (zimmers.net, C64-Wiki, MJK, bitsavers, cpcwiki, alldatasheet) | links only, opened in the player's browser | no document or text copied into the repo |
