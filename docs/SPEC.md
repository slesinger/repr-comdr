# repr-comdr: specifikace projektu

Stav: pracovní verze. Rozhodnutí v sekci 3 až 6 odsouhlasil Honza 20. 12. 2026.

## 1. Cíl hry

Simulátor opravářské dílny pro Commodore, primárně C64. Hráč využívá skutečné technické
znalosti: čte schémata, měří, hledá a opravuje závady na desce. Hra stojí na:

- skutečné technické dokumentaci (schémata, datasheety, servisní manuály),
- skutečném hardwaru a jeho simulaci (CPU 6510, VIC-II, SID, CIA, PLA, paměti, napájení),
- skutečných případech oprav (typické a známé závady C64),
- 3D pracovním stole, kde jsou díly zobrazeny ve 3D s texturami ze skutečných fotografií.

## 2. Cílové platformy

| Platforma | Priorita | Poznámka |
|---|---|---|
| Linux (desktop) | primární | hlavní vývojová a testovací platforma |
| Windows (desktop) | plná podpora | |
| macOS (desktop) | plná podpora | |
| Web (prohlížeč) | sekundární | ověřit brzy malým prototypem |

Webový prototyp má co nejdřív ověřit:

- export z Godotu do webu: WebGPU, s fallbackem na WebGL 2,
- komprimované a postupně načítané (streamované) textury, aby fotky dílů nebyly neúnosně velké,
- běh simulačního jádra v Rustu zkompilovaného do WebAssembly.

## 3. Architektura

```
+-------------------------------------------+
|  Hra / 3D pracovní stůl  (Godot, GDScript) |
+---------------------+---------------------+
                      | GDExtension (godot-rust / gdext)
+---------------------v---------------------+
|  Simulační jádro HW  (Rust)                |
|   - emulace čipů a sběrnic                 |
|   - vrstva závad (fault layer)             |
+-------------------------------------------+
   kompiluje se nativně i do WebAssembly
```

- **Simulační jádro v Rustu.** Samostatná knihovna (crate), testovatelná bez grafiky
  (`cargo test`), kompilovatelná nativně i do WebAssembly. Nesmí záviset na Godotu.
- **Hra v Godotu.** 3D stůl, UI a herní logika ve skriptech GDScript.
- **Propojení** přes GDExtension pomocí godot-rust (crate `godot`, projekt gdext).
- **Vrstva závad** (vadné čipy, vyschlé kondenzátory, přerušené cesty, studené spoje apod.)
  se píše od nuly a je jádrem hry. Musí umět ovlivnit chování simulovaného HW tak, aby se
  závada projevila stejně jako na skutečném stroji (např. černá obrazovka, rozsypané znaky,
  chybějící zvuk) a aby se dala měřit hráčovými nástroji.

## 4. Licence a původ kódu

- **Licence projektu: MIT** (soubor [`LICENSE`](../LICENSE)).
- **Žádný kód pod GPL/LGPL/AGPL.** VICE slouží jen jako reference pro porovnání chování
  (spustit a porovnat výstup). Kód z VICE se nevkládá, nepřepisuje ani neodvozuje.
- **Převzetí existujících částí emulátorů** je v pořádku, pokud mají licenci slučitelnou
  s MIT (MIT, Apache-2.0, BSD, Zlib, ISC; MPL-2.0 jen jako nezměněná závislost) a dobrou
  kvalitu. Licence se ověřuje u každé části zvlášť, před použitím.
- **Pozor na SID.** reSID a vše odvozené z VICE/reSID je GPL (např. Rust port `resid-rs`
  je GPL-3.0+). Pokud se nenajde slučitelná a kvalitní alternativa, SID se napíše od nuly
  z dokumentace (datasheet 6581/8580, veřejně dostupné analýzy a měření).
- Podrobná pravidla: [`docs/LICENSING.md`](LICENSING.md). Evidence cizích částí:
  [`THIRD_PARTY.md`](../THIRD_PARTY.md).

### Zjištěné licence kandidátů (ověřeno na crates.io 20. 12. 2026)

| Projekt | Licence | Použitelnost |
|---|---|---|
| `godot` (godot-rust / gdext) | MPL-2.0 | ano, jako nezměněná závislost |
| Godot Engine | MIT | ano |
| `mos6502` | BSD-3-Clause | ano, kandidát na CPU (ověřit přesnost a nedokumentované instrukce) |
| `w65c02s` | Zlib | licenčně ano, ale jde o 65C02, ne NMOS 6502/6510 |
| `zinc64` (Rust emulátor C64) | GPL-3.0+ | **ne** (jen jako reference chování) |
| `resid-rs` | GPL-3.0+ | **ne** |
| VICE | GPL-2.0+ | **ne** (jen jako reference chování) |

## 5. Pravidla pro obsah repozitáře

Repozitář je teď privátní, ale musí jít **kdykoli přepnout na veřejný** bez problémového
obsahu. Proto:

- Každá cizí věc (kód, fotky, textury, 3D modely, dokumenty, zvuky, fonty, ROM) má
  při přidání zapsaný zdroj a licenci v [`THIRD_PARTY.md`](../THIRD_PARTY.md).
- **ROM obrazy C64 (KERNAL, BASIC, CHARGEN) ani jiné ROM a firmware od Commodore
  se do repozitáře nikdy neukládají.** Jsou chráněné autorským právem. Hra je načte
  z umístění, které zadá uživatel, případně použije vlastní svobodnou náhradu.
- Hry, dema a obrazy disket/kazet (`.d64`, `.t64`, `.tap`, `.crt`, `.prg`) třetích stran
  se neukládají. Vlastní testovací programy jsou v pořádku.
- Naskenované servisní manuály, schémata a datasheety se ukládají jen s doloženou licencí,
  která to dovoluje. Jinak se na ně jen odkazuje (URL) a z nich se čerpají fakta.
- Fotky dílů: vlastní fotky Honzy nebo fotky s licencí CC0 / CC BY / CC BY-SA
  (u CC BY a CC BY-SA s uvedením autora). Fotky z webu bez licence ne.

## 6. Rozsah 1. fáze

Odsouhlaseno Honzou 20. 12. 2026.

### Cílový hardware

- **Pouze C64 s krátkou deskou (short board), ASSY 250469** (C64C a pozdní „breadbin“).
  Modelujeme poslední revizi krátké desky. Konkrétní revizi a osazení
  (čipy, hodnoty součástek) je při implementaci potřeba ověřit podle schémat a fotek desky.
- Disková jednotka 1541-II je ve hře od #106 (vlastní implementace, bez DOS ROM).
- Freezery Action Replay, Nordic Power a Retro Replay hra umí ze souborů hráče. Jejich
  firmware se do repozitáře neukládá (stejně jako ROM Commodore).

### Úroveň simulace

Velmi realistická simulace **na úrovni součástek**, ne jen na úrovni čipů:

- pasivní součástky: kondenzátory, rezistory, diody,
- desky plošných spojů: přerušené cesty, studené a prasklé spoje,
- vady čipů: vadný pin ROM, špatný signál, „upečená“ (vadná) ROM, přehřívající se SID apod.,
- simulace **napětí, proudů a teplot**, aby se závady daly měřit a aby se projevovaly
  realisticky (zahřívání, závislost na čase, nestabilní chování).

### Nástroje hráče

- multimetr (napětí, odpor, průchodnost, diody),
- osciloskop,
- logická sonda,
- testovací přípravek (test harness),
- **Dead Test cartridge**, která reaguje na skutečný simulovaný stav HW
  (výsledky testu vyplývají ze simulace, ne ze skriptu).
  Originální firmware Dead Test (Commodore) je chráněný autorským právem, takže se
  do repozitáře neukládá. Hra ho buď načte od uživatele jako ROM, nebo použijeme
  vlastní svobodně licencovanou diagnostickou cartridge se stejnou funkcí.

## 7. Otevřené otázky

- Svobodná náhrada KERNAL/BASIC (vlastní minimální ROM, nebo např. MEGA65 OpenROMs
  po ověření licence), aby hra fungovala i bez originálních ROM.
- Výběr CPU jádra: převzít `mos6502` (BSD-3), nebo napsat vlastní cyklově přesné jádro 6510.
- Jak přesně simulovat analogové jevy (napájení, kondenzátory, video signál) pro potřeby
  měření multimetrem a osciloskopem ve hře.
