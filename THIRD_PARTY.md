# Third-party components and assets

Every piece of code or asset not created for this project must be listed here
when it is added. See [docs/LICENSING.md](docs/LICENSING.md) for the policy.

## Code

| Component | Location in repo | Source (URL) | Author | License | Verified on | Notes |
|---|---|---|---|---|---|---|
| godot-rust: `godot`, `godot-core`, `godot-ffi`, `godot-macros`, `godot-codegen`, `godot-bindings`, `godot-cell`, `gdextension-api` | Cargo dependency | https://github.com/godot-rust/gdext | godot-rust contributors | MPL-2.0 | 2026-12-20 | unmodified dependency only |
| `serde`, `serde_core`, `serde_derive`, `serde_spanned` | Cargo dependency | https://crates.io | various | MIT OR Apache-2.0 | 2026-12-20 | transitive |
| `toml`, `toml_datetime`, `toml_parser`, `toml_writer` | Cargo dependency | https://crates.io | various | MIT OR Apache-2.0 | 2026-12-20 | transitive |
| `glam`, `libc`, `proc-macro2`, `quote`, `syn`, `heck`, `nanoserde`, `unicode-ident` | Cargo dependency | https://crates.io | various | MIT OR Apache-2.0 (unicode-ident also Unicode-3.0) | 2026-12-20 | transitive |
| `indexmap`, `hashbrown`, `equivalent` | Cargo dependency | https://crates.io | various | MIT OR Apache-2.0 | 2026-12-20 | transitive (toml) |
| `nanoserde-derive`, `venial`, `winnow` | Cargo dependency | https://crates.io | various | MIT | 2026-12-20 | transitive |
| Godot Engine 4.8 | runtime, not in repo | https://godotengine.org | Godot Engine contributors | MIT | 2026-12-20 | editor/export templates installed separately |

Licenses of Cargo dependencies are enforced in CI by `cargo-deny` (see `deny.toml`).

## Assets (photos, textures, 3D models, sounds, fonts, documents)

| Asset | Location in repo | Source (URL) | Author | License | Verified on | Modifications |
|---|---|---|---|---|---|---|
| _none yet_ | | | | | | |

## External references (not included in the repo)

Used only to compare behaviour or read facts; no code or content copied.

| Reference | URL | License | Use |
|---|---|---|---|
| VICE emulator | https://vice-emu.sourceforge.io/ | GPL-2.0+ | behaviour comparison only |
