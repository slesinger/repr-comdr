# Balíčky pro distribuci

Hotové balíčky hry dělá `scripts/package.sh`. Vše se skládá do `build/`
(v `.gitignore`), archivy k rozeslání jsou v `build/dist/`.

```
scripts/package.sh linux            # build/dist/repr-comdr-<verze>-linux.tar.gz
scripts/package.sh windows          # build/dist/repr-comdr-<verze>-windows.zip
scripts/package.sh macos            # build/dist/repr-comdr-<verze>-macos.zip (.app)
scripts/package.sh web              # build/dist/repr-comdr-<verze>-web.zip
scripts/package.sh linux windows    # víc cílů najednou; `all` = všechny čtyři
```

Volby: `--install-godot` (stáhne Godot a export šablony, ~1 GB, ověří SHA-512),
`--debug` (ladicí build knihovny i exportu), `--no-test` (přeskočí `cargo test`).

Co skript dělá: `cargo test`, debug build knihovny pro editor, import projektu,
pak pro každý cíl release build Rust knihovny na místo, které čeká
`game/repr_comdr.gdextension`, export Godotem podle `game/export_presets.cfg`
a zabalení spolu s `LICENSE`, `THIRD_PARTY.md`, složkou `cartridges/` (jen
návod, sem hráč dává své `.crt`) a `VERSION.txt` (verze z
`Cargo.toml` + commit). Testovací skripty `game/tests/` se do balíčku nedávají.

Verze Godotu je v `GODOT_VERSION` (stejně jako v `dev-build.sh` a CI). Šablony
exportu musí přesně odpovídat verzi editoru.

## Co je potřeba podle cíle

| Cíl | Kde stavět | Navíc potřeba |
|-----|------------|---------------|
| Linux x86_64 | Linux | nic |
| Windows x86_64 | Linux (křížově) nebo Windows (Git Bash) | Linux: `sudo apt install gcc-mingw-w64-x86-64` |
| macOS universal | Mac, nebo GitHub workflow | Mac: Xcode Command Line Tools |
| Web | Linux | Rust nightly + emsdk 3.1.74 (viz níže) |

### macOS

Knihovna pro macOS se staví na Macu (Apple Silicon + Intel, spojí `lipo`).
Bez Macu jsou tři cesty:

1. **GitHub workflow „Package“** (doporučeno): na GitHubu *Actions → Package →
   Run workflow*. Postaví Linux, Windows, web i macOS (na macOS runneru) a hotové
   archivy nechá jako artefakty běhu. Spouští se i při pushnutí tagu `v*`.
2. `MACOS_DYLIB=/cesta/librepr_godot.dylib scripts/package.sh macos` s
   knihovnou postavenou jinde (např. z artefaktu workflow).
3. `cargo-zigbuild` (experimentální, neověřeno).

Balíček je podepsaný jen ad-hoc a není notarizovaný. Hráč ho musí poprvé otevřít
přes pravé tlačítko → *Otevřít*, případně `xattr -cr repr-comdr.app`. Pro
notarizaci je potřeba Apple Developer účet (99 USD/rok), řeší se v presetu
`macOS` (`codesign/*`, `notarization/*`).

### Windows

`.exe` není podepsaný, SmartScreen proto při prvním spuštění varuje
(*Další informace → Přesto spustit*).

### Web

Jak hru dostat na `hondani.com/repr-comdr`, popisuje [hosting.md](hosting.md).
Jednorázová příprava:

```
git clone https://github.com/emscripten-core/emsdk.git ~/emsdk
~/emsdk/emsdk install 3.1.74 && ~/emsdk/emsdk activate 3.1.74
source ~/emsdk/emsdk_env.sh      # v každém novém terminálu
```

Nightly Rust (`rust-src`, cíl `wasm32-unknown-emscripten`) si skript doinstaluje
sám. Web podpora v godot-rust je experimentální, skript proto dělá navíc:

- **Upravená kopie `godot-core`.** Verze 0.5.6 se pro 32bitový wasm nepřeloží,
  čeká u `Variant` zarovnání 8 místo 4. `patch_godot_core` ho opraví v kopii
  v `target/web-patch/`, jen pro tento build. Po opravě upstream ho smaž.
- **`panic=abort`.** Panika v Rustu hru na webu ukončí, na desktopu se jen zapíše.
- **`api-custom`.** Prebuilt API godot-rust je jen 64bitové, pro web se generuje
  z editoru Godot (feature `web` místo `native`).

Build je bez vláken, takže server nepotřebuje hlavičky COOP/COEP. Godot na webu
místo Forward+ použije renderer Compatibility, vzhled se proto může mírně lišit.
Vlastní ROM vybírá hráč dialogem prohlížeče a zůstávají jen u něj.

Lokálně vyzkoušet: `cd build/web && python3 -m http.server`, pak
`http://localhost:8000`.

## Vydání (release)

1. Zvyš `version` v `Cargo.toml` a uprav `.github/release-notes.md`, pošli do `main`.
2. Na GitHubu *Releases → Draft a new release*, zadej nový tag `v0.2.0` (musí
   odpovídat verzi), cíl `main` a dej *Publish release*. Popis může zůstat prázdný.
   Totéž udělá `git tag v0.2.0 && git push origin v0.2.0`.

Workflow „Package“ pak sestaví všechny čtyři balíčky a k release přidá
Linux, Windows a macOS balíček, i s kontrolními součty a popisem. Web balíček
do release nejde; zůstává jen jako artefakt běhu workflow (pro webový server
viz [hosting.md](hosting.md)). Trvá to asi půl hodiny, nejdéle macOS.
Když GitHub nemá volný Mac, vydají se ostatní balíčky bez něj. Chybějící doplní
*Actions → Package → běh pro daný tag → Re-run failed jobs*.

## Ověřeno

Linux a Windows balíčky postavené na Linuxu (Godot 4.8); Linux balíček po
rozbalení běží headless bez chyb. Windows `.exe` zatím nikdo nespustil.
macOS balíček
(2026-12-22) postavil workflow „Package“ bez chyb, na Macu ho zatím nikdo nespustil.

Web (2026-12-21): hra běžela v Chromiu bez grafické karty, ze složky
`/repr-comdr/`: načtení, ovládání, zapnutí stroje, výběr souboru s ROM. Firefox,
Safari, telefon, zvuk poslechem a plynulost na běžném počítači zatím nikdo
nezkoušel.
