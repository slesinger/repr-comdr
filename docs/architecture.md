# Architektura a struktura repozitáře

Stav: první prototyp (20. 12. 2026). Doplňuje [`SPEC.md`](SPEC.md), sekce 3.

## Struktura

```
Cargo.toml                 Cargo workspace
deny.toml                  cargo-deny: povolené licence (žádné GPL/LGPL/AGPL)
crates/
  c64-hw/                  simulační jádro (čistý Rust, bez Godotu, jde do WASM)
    src/board.rs           popis desky: součástky, piny, sítě (načítá TOML)
    src/fault.rs           vrstva závad (vlastní návrh)
    src/sim.rs             vyhodnocení: napájecí větve, signály, příznaky, měření
    src/pla.rs             paměťová mapa C64 podle PLA
    src/machine.rs         běžící stroj: CPU 6510 (crate mos6502) na sběrnici C64 se závadami
    src/cartridge.rs       cartridge: obrazy .crt a přepínání bank
    src/asm.rs             vlastní dvouprůchodový assembler 6502
    src/firmware.rs        obsah desky ROM: vlastní KERNAL (U4) a znaková ROM (U5)
    src/bin/diagcart.rs    zapíše diagnostickou cartridge do .crt/.bin
    rom/diag.s             vlastní diagnostická ROM (náhrada Dead Test)
    rom/kernal.s           vlastní náhradní KERNAL (boot až po READY.)
    rom/font*.s            vlastní font: znaky, malá písmena, grafika
    src/case.rs            případ opravy = deska + skryté závady + příběh zákazníka
    src/effort.rs          body úsilí: ceny akcí, rozpočet případu, hodnocení
    src/docs.rs            odkazy na dokumentaci k dílům (data/docs.toml)
    data/boards/250469.toml   deska ASSY 250469 (Rev B), každý údaj se zdrojem
    data/cases/*.toml         případy oprav
  repr-godot/              GDExtension (godot-rust), jen převod typů pro Godot
game/                      Godot 4 projekt
  repr_comdr.gdextension   odkaz na knihovnu z target/
  scenes/, scripts/        3D stůl, UI
  tests/run_tests.gd       headless integrační testy
.github/workflows/ci.yml   CI
```

## Princip

- **Všechno chování HW je v `c64-hw`.** Godot jen kreslí a předává akce hráče.
  Díky tomu jde jádro testovat `cargo test` a později spustit ve webu (WASM).
- **Data desky a případů jsou v TOML**, ne v kódu. Nový případ = nový soubor
  v `data/cases/`; test `every_builtin_case_is_broken_and_fixable` hlídá, že je
  případ na začátku rozbitý a výměnou vadných dílů opravitelný.
- **Ověřenost dat.** Soubor desky má tabulku zdrojů (service manual, wiki,
  měření, opravářské deníky). Součástka má `verified = true` jen tehdy, když
  označení a typ potvrzují aspoň dva nezávislé zdroje; načítání desky to
  vynucuje. Pin s klíčem `src` je doložený zdrojem, pin bez něj je z obecné
  znalosti datasheetu a čeká na ověření. Hra obojí u dílu ukazuje.
  Ze zdrojů bereme jen fakta, žádné texty ani obrázky.
- **Případy ze skutečných oprav.** Každý případ cituje zdroj (opravářský deník,
  service manual). Test hlídá, že žádný případ ani součástka nejsou bez zdroje.
- **Napájení je řízené daty.** Sítě mají jmenovité napětí, pojistky, usměrňovací
  můstky, zenerky a tranzistory se vyhodnocují podle svých pinů a elektrických
  parametrů (`params` v TOML: `vz`, `vbe`, `ripple_v` …) a čip „běží“, jen když všechny
  jeho napájecí piny vidí svou větev. Proto třeba přerušená F1 na 250469 vypne jen
  SID (8580 bere 9 V), zatímco VIC-II 8565 jede na 5 V a obraz zůstane.
- **Napájení SID na 250469 je diskrétní** (ověřeno ze schématu Rev B na
  zimmers.net, parts listu v service manualu a C64-Wiki): deska nemá třívývodový
  stabilizátor. 9 V AC → F1 1,5 A → můstek CR2 → „9V UNREG“ ~11,4 V (C63). Nábojová
  pumpa C45/CR4/CR3/C66 k tomu přičte další špičku AC → ~22,5 V. Z toho sériový
  stabilizátor Q5 (2SC1384), bázi drží zenerka CR7 přes R100 1,8 k (9,6 V pro 8580,
  12,6 V pro 6581) → SID pin 28 ≈ 9,0 V. Z +9 V se napájí i Q3 (2SC1815), emitorový
  sledovač, který vede zvuk ze SID pin 27 na A/V konektor.
- **Závady na úrovni součástek:** `dead`, `open`, `short`, `overvoltage`. Zkrat
  v můstku CR2 při zapnutí přepálí F1; samotná nová pojistka se znovu přepálí,
  dokud se nevymění i můstek. Přerušená zenerka CR7 pustí na SID ~22 V.

## Běžící CPU a diagnostická cartridge

Kdykoli má CPU hodiny, na desce **běží skutečný 6510** (crate `mos6502`,
BSD-3, prochází funkčními testy Klause Dormanna). Simulace při zapnutí předá
sběrnici zdraví každého čipu (`Wiring`): kdo je napájený a živý a které piny
jsou zaseknuté. Každý přístup CPU pak jde přes dekódování PLA k čipu, který
odpovídá:

- **Mrtvý čip** nebudí datovou sběrnici, CPU přečte, co na ní zůstalo (open bus).
- **Zaseknutý pin** (`stuck_pin`) vnutí svůj bit tam, kde čip data vydává nebo
  ukládá. Datové bity DRAM se odvozují z pinů v datech desky (U10 = D0–D3 na
  pinech 2, 3, 15, 17; U11 = D4–D7), barevná RAM z pinů D8–D11 (na 250469 je
  uvnitř Super PLA U8, piny 18–21; ověřeno ze schématu Rev B).
- **Mrtvá PLA:** žádný chip select, CPU čte jen open bus a bloudí; VIC-II nemá
  co zobrazit. Obraz i logická sonda (ROMH plave) z toho **vyplynou**, nejsou
  naskriptované.
- **Logická sonda** na sběrnici (A0–A15, D0–D7, R/W, chip selecty) ukazuje, co se
  na lince opravdu dělo za poslední 2 s (jako prodloužení pulzů u skutečné sondy).
  Vybavovací signály I/O (/VIC, /SID, IO1, IO2), /CS ROM za hradlem U3, RAM R/W,
  /IRQ, /NMI, porty obou CIA, sériová sběrnice i P0–P3 se zaznamenávají také
  (`machine/trace.rs`).
- **Obraz:** VIC-II (`src/vic.rs`) kreslí 384×272 bodů cyklus po cyklu a čte
  paměť přes stejnou vrstvu závad (vadná DRAM = smetí na obrazovce, i ve
  spritech). Paleta: měření Pepto (jen čísla).

**Vlastní firmware desky.** ROM Commodore nedodáváme. V U4 (BASIC+KERNAL) je
náš **otevřený KERNAL** (`rom/kernal.s`, MIT): reset, zásobník, inicializace
CIA/portu/SID, vymazání RAM a test RAM od $0800 výš (zastaví se na prvním
vadném bajtu, takže vadná horní RAM ukáže méně „BYTES FREE“; zdravá deska
38911), nastavení VIC-II, úvodní řádek, „READY.“ a blikající kurzor. KERNAL
čte **klávesnici** (matice 8×8 přes CIA 1: PA vybírá sloupec, PB čte řádky)
a píše znaky na obrazovku od 7. řádku (písmena, číslice, mezera, RETURN, DEL).
Ve hře klávesa F10 (nebo „Type on the C64“ v panelu VIEW) udělá z klávesnice PC
klávesnici C64. Totéž platí, dokud je klávesnice C64 vybraný díl (#111): klik
na ni ji označí, klik vedle nebo Escape psaní ukončí. F1–F8 patří
C64 (sudé se SHIFT), hra sama používá jen F9 a výš (#114): F9 panel obrazovky,
F10 psaní. Zaseknutý pin portu CIA 1 tak umlčí celý řádek kláves.
Referenční deska klávesy nedostává, proto se po psaní obraz porovnává jen nad
oblastí psaní. BASIC v něm není. V U5 je **vlastní znaková ROM**: náš font
5×7, malá písmena, vlastní grafické znaky a inverzní poloviny jako na skutečném
čipu. Obě se sestaví naším assemblerem při startu.

**Vlastní ROM hráče (#104).** Skutečný BASIC a KERNAL hráč vybere v okně
Settings (`game/scripts/rom_settings.gd`); ukládá se jen cesta k souboru
(`user://settings.cfg`). `Firmware::from_images` bere 8KB BASIC a KERNAL, nebo
16KB ROM 251913 pro obojí, a 4KB znakovou ROM. Platí od dalšího zapnutí.
Originální KERNAL potřebuje přerušení: CIA 1 (časovače A/B, i B počítající A)
a raster VIC-II táhnou /IRQ, CIA 2 a klávesa RESTORE /NMI. TOD
zatím chybí. S vlastním BASICem se obraz posuzuje jen do prvního
stisku klávesy, pak platí poslední verdikt (program si s obrazem může dělat
cokoli). Vyhodnocení opravy běží vždy s naším firmwarem. Klávesy
PC převádí `c64_keys.gd` podle napsaného znaku.

**Cartridge hráče (#119, #120).** Menu konektoru CN6 (nebo tlačítko „Own cart“)
otevře dialog (`game/scripts/cartridge_dialog.gd`): seznam jako při otevírání
souboru, s podsložkami, hledáním, druhem cartridge a našimi dvěma testovacími.
Bere soubory `.crt` ze složky `cartridges` vedle hry (na Macu vedle `.app`,
ze zdrojáků `game/cartridges`, na webu soubory přidané v Settings a uložené v
prohlížeči); v Settings jde vybrat jiná složka (`game/scripts/cartridges.gd`).
Přepínání bank je v `cartridge.rs`: `Mapper` = druh desky, `CartPort` = živý
stav registrů, linek /GAME a /EXROM. Umí CRT typ 0, 5 Ocean, 7 Fun Play,
8 Super Games, 15 C64 Game System, 17 Dinamic, 19 Magic Desk a 32 EasyFlash
(bez zápisu do flash). Registry podle CRT.TXT Petera Scheperse a EasyFlash
Programmer's Guide.

**Freezery.** CRT typ 1 Action Replay (4.x až 6), 9 Nordic Power / Atomic Power
a 36 Retro Replay. Není to jeden a tentýž klon: mají společný registr $DE00
(GAME, EXROM, vypnutí, banka, RAM, konec zmrazení), ale liší se:

| | ROM | RAM | navíc |
|---|---|---|---|
| Action Replay | 32 KB | 8 KB | |
| Nordic Power | 32 KB | 8 KB | hodnota $22: ROM na $8000 a RAM na $A000 |
| Retro Replay | 64 KB (128 KB flash) | 32 KB | $DE01, čtení registrů, zrcadlo na $DE02 místo $DF00 |

Tlačítko Freeze stáhne /IRQ a /NMI. Logika cartridge pak čeká na tři zápisy
CPU za sebou (uložení PC a stavu na zásobník), přepne na Ultimax s bankou 0 a
vektor přerušení už dodá její ROM. Reset stáhne /RESET: CPU, CIA, SID, mechanika
a logika cartridge začnou znovu, RAM a VIC-II zůstanou, jak byly. Obě tlačítka
jsou v menu konektoru CN6 a panelu obrazovky. Zdroje: ar.c64.org/wiki, stránky
„Inside Replay“, „Inside Replay Essentials“, „Action Replay“ a „Nordic Power“.
Prameny neříkají, kam jde zápis na $8000 se zapnutou RAM mimo Ultimax;
model zapisuje do RAM cartridge i C64. Chybí: zápis do flash a clockport Retro
Replay, zatuhnutí Action Replay při čtení $DE00 a starší nebo jiné freezery
(Action Replay MK2 až MK4, Final Cartridge III, Super Snapshot). Firmware
volá rutiny původního KERNALu, takže potřebuje ROM hráče ze Settings.

**VIC-II po cyklech.** `src/vic.rs` je psaný od nuly podle článku Christiana
Bauera „The MOS 6567/6569 video controller (VIC-II)“ a Programmer's Reference
Guide; kód z emulátorů v něm není. Umí všech osm grafických režimů (tři
neplatné jsou černé), jemný posun, 24/25 řádků a 38/40 sloupců, otevření
rámečku, osm spritů (zvětšení, multicolor, priorita, kolize, opakované použití)
a přerušení od rastru a kolizí. Na řádku se znaky (bad line) a při čtení spritů
zastaví CPU. Jádro 6502 počítá po celých instrukcích, proto `BusCycles` pro
každý opcode ví, které cykly čtou a které píšou: přístup do paměti nebo
registru se stane v posledním cyklu instrukce, INC/ASL zapíše nejdřív starou
hodnotu (tak hry potvrzují `$D019`) a vstup do přerušení stojí 7 cyklů. Obraz
je vždy poslední dokreslený snímek. Chybí světelné pero, šedé body 8565 při
zápisu barvy a drobné rozdíly mezi revizemi při změně režimu uprostřed řádku.

**Klávesnice a case (#10).** Klávesnice je součástka `KB1` (druh `keyboard`,
mimo desku, na zástrčce jako zdroj); piny odpovídají CN1. Závady: `dead_key`
(jeden kontakt, spraví ho vyčištění nebo jiná klávesnice) a `cold_joint` na
pinu zástrčky (utržený vodič = celá řada nebo sloupec, spraví ho připájení).
Test harness sedí na stejném konektoru, takže rozliší klávesnici od CIA
(zakázky 020 a 021 proti 012). `game/scripts/keyboard.gd` kreslí 66 kláves, na
které jde klikat; SHIFT, CTRL a C= drží do další klávesy. `c64c_case.gd` kreslí
C64C: „Put the case on“ složí desku, klávesnici a LED do case, do zavřeného
počítače se dá dostat jen přes porty. Tvar je odhad podle vnějších rozměrů,
bez fotek a bez loga výrobce.

**Disketová jednotka 1541-II (#106).** Stojí vlevo od desky; kabel do CN4 ji
i zapne (self test: červená LED asi na 1,2 s). Sběrnice je skutečná: CIA 2 PA3–PA5
přes U22 (7406) táhne ATN, CLK a DATA, PA6/PA7 je čtou, vše jako wired-AND po
jednotlivých instrukcích. Mrtvý U22 nebo CIA 2 = „device not present“. Počítač
v jednotce emulovaný není, protože DOS ROM Commodore nedodáváme:
`src/drive.rs` je vlastní implementace protokolu (LISTEN/TALK, EOI, kanály
0–15, čtení, zápis, příkazy I, V, S, R, N, U). LOAD a SAVE tedy dělá KERNAL
v C64, ale fastloadery, které nahrávají kód do jednotky, nefungují. Bez
vlastních ROM hráče LOAD není, náš KERNAL ho nemá. Disketu (`src/d64.rs`,
35 stop) lze v Settings vyměnit za vlastní `.d64`; zápisy zůstávají v paměti,
soubor hráče se nemění. Výchozí disketu skládá `src/disk_tools.rs` z
`rom/disk/*.s`: DEMO (Bach, tři hlasy a filtr), SID, KEY a RAM CHECK, COLOURS.
Protokol testuje vlastní 6502 master s časováním podle dokumentace KERNALu;
s originálními ROM ho musí vyzkoušet hráč.

**Co ukazuje TV** se posuzuje proti **zdravé desce běžící v souběhu**
(stejný firmware, stejný čas): jednobarevný obraz = černá obrazovka, shoda se
zdravou deskou = v pořádku, jinak smetí. Zákazník (`case::evaluate`) i testy
nejdřív nechají stroj 2 s nabootovat. Všech pět případů teď dává svůj příznak
z emulace: mrtvá PLA a zaseknutý D7 v U11 = černá (KERNAL spadne na
zásobníku dřív, než nastaví VIC-II), mrtvá U5 = smetí, ostatní READY.
Napájení, hodiny a zvuk dál počítá funkční model.

Zjednodušení: časování po instrukcích (ne po půlcyklech; VIC-II sám po
cyklech); CIA jen registry a časovače A/B s přerušením, bez TOD; open bus = poslední bajt, který CPU na sběrnici viděl.

**Diagnostická cartridge** (`rom/diag.s`, vlastní kód pod MIT, žádný kód
Commodore ani Dead Test) je Ultimax cartridge 8 KB na $E000. Nepotřebuje
KERNAL ani znakovou ROM (VIC-II bere tvary znaků z ROMH na $F000). Postup:

1. Inicializace VIC-II, CIA a SID bez použití RAM.
2. Test zero page a zásobníku jen v registrech. Při chybě bliká celá obrazovka:
   počet bliknutí = nejnižší vadný datový bit + 1 (1–4 = U10, 5–8 = U11 na 250469).
3. Test obrazové RAM a barevné RAM, pak ve smyčce RAM $0200–$0FFF a obě CIA
   (DDRB a časovač A); výsledky „OK“ / „BAD“ s vadnými bity, počítadlo průchodů.
4. S naším test harness (#33; smyčky: konektor klávesnice CIA 1 PA0–7 ↔
   PB0–7, user port CIA 2 PB0–3 ↔ PB4–7; vlastní návrh, ne Commodore)
   test portů oběma směry, řádky KEYBOARD PORT / USER PORT; bez harness
   „NO HARNESS“. Porty CIA mají v modelu piny 2–17 (PA/PB, datasheet 6526),
   zaseknutý pin portu se projeví v testu i jako příznak „SOME KEYS DEAD“
   (CIA 1). Případ 012.
5. Na konci každého průchodu zvukový test (#30): tóny C, E, G postupně na
   hlasech 1–3 (trojúhelník, pila, pulz), každý ~0,26 s. Technik poslouchá.

**SID test cartridge** (`rom/sidtest.s`, MIT, #32) je testovací program pro
zvukový čip, protože disketová jednotka je mimo fázi 1: stupnice C dur na
každém hlase s každým průběhem (12 kroků po ~0,8 s, právě hrající řádek je
bílý), pak sweep hlasitosti 15→0, a znovu. Na rozdíl od diagnostické cartridge
věří RAM. V UI je v panelu nástrojů (CARTRIDGES); port je jeden, cartridge se
navzájem nahrazují. Pro skutečný C64: `cargo run -p c64-hw --bin diagcart --
--sid sidtest.crt`. Další testovací programy jsou na disketě 1541-II.

**Zvuk ze SID** (`src/sid.rs` a `src/sid/`, vlastní kód pod MIT podle popisu
registrů, datasheetu a popisů změřených čipů, nic z reSID) počítá čip 8580 po
jednotlivých cyklech phi2:

- `wave.rs`: 24bitový akumulátor, čtyři průběhy, kruhová modulace, hard sync
  (na náběžné hraně nejvyššího bitu zdroje), 23bitový šumový registr. Šum
  zvolený spolu s jiným průběhem registr postupně vynuluje a oživí ho až test
  bit. Bez zvoleného průběhu drží převodník asi sekundu poslední hodnotu.
- `envelope.rs`: skutečné čítače ADSR (15bitový čítač rychlosti, dělič pro
  exponenciální dobíhání, 8bitová obálka) včetně „ADSR bugu“: přechod na
  kratší periodu může obálku zdržet až o 33 ms.
- `filter.rs`: filtr se dvěma integrátory podle C70/C71 (viz níže).
- `output.rs`: cesta na desce podle schématu Rev B (R9 10 k + C74 1000 pF =
  dolní propust 15,9 kHz, C77 10 µF odřízne stejnosměrnou složku) a převod
  z 1 MHz na 44,1 kHz přes sinc filtr, takže vysoké tóny nefalšují.

Registry jen pro zápis vracejí při čtení asi půl sekundy poslední bajt ze
sběrnice čipu. Samply přes `$D418` jsou na 8580 slyšet jen slabě, jako ve
skutečnosti. Odhady, ne měření: tvar kombinovaných průběhů (model bitů, které
se navzájem stahují k nule), křivka rezonance, doby vybíjení a zbytkový
stejnosměrný posun. Chybí 6581, zkreslení filtru a EXT IN; C74, C76 a C77
nejsou zatím díly na desce, takže se nedají pokazit.

`C64Bus` dotaktuje čip při každém zápisu a čtení SID a na konci snímku
(`take_audio`, drží max. 0,5 s). Tichý čip přeskakuje dopředu, hrající stojí
asi 3 % jednoho jádra. `Simulation::take_audio` pustí zvuk na A/V konektor,
jen když projde deskou (pojistka, napájení 9 V, buffer Q3), jinak ticho. Godot
ho přehrává přes `AudioStreamGenerator`. Zda je slyšet, dál rozhoduje funkční
model, syntéza jen dodá, co zní.

ROM se sestaví vlastním assemblerem (`src/asm.rs`) při startu hry, takže repo
nepotřebuje cizí nástroje. Pro skutečný C64 (např. C64 Ultimate):

```
cargo run -p c64-hw --bin diagcart -- diag.crt   # obraz cartridge .crt
cargo run -p c64-hw --bin diagcart -- diag.bin   # 8 KB pro EPROM
```

Případ 003 teď místo „mrtvé“ U11 modeluje zaseknutý D7 (pin 17), jak ho popisuje
zdrojový opravářský deník (Dead Test ukázal na datový bit 7).

## Zakázky a obtížnost

Každý případ (`data/cases/*.toml`) má povinné pole `difficulty` 1–5
(Apprentice, Technician, Repairer, Expert, Wizard; `case::DIFFICULTY_NAMES`).
Tlačítko „New Repair“ v sekci JOB vybere náhodný případ zvolené obtížnosti
(`case::ids_for_difficulty`: přesně ta úroveň, jinak nejbližší nižší, jinak
vyšší, která nějaké případy má). Název a id případu jsou skryté, hráč vidí jen
popis od zákazníka; po opravě se případ odhalí. Rozbalovací seznam případů
zůstává pro trénink. Zařazení stávajících případů do úrovní je zatím odhad.

Těžší úrovně (#21): případ může mít víc závad najednou (`faults` je seznam;
úroveň 5 Wizard musí mít aspoň dvě, hlídá test) a pole `unreadable` se
seznamem dílů s nečitelným popiskem. Takový díl ukazuje jen označení na desce
(U5), bez typu čipu a bez odkazů na datasheet; hráč ho určí podle schématu a
pozice. Případy 009 (F1 + U5, Expert) a 010 (C66 + U11, Wizard).

Závady na signálu: `cold_joint {component, pin}` = prasklý / studený spoj
jedné nožičky. Nožička je vlastní uzel mimo síť (`U11~17`): ohmmetr z ní na
jiný pin téže sítě ukáže OL, logická sonda „floating“, diodový test vidí jen
vlastní přechod čipu. Pro funkci se datový bit čte jako 1, výstup logiky
plave, spoj na napájecím pinu = čip bez napájení. Oprava: „Resolder this pin“
(`Simulation::reflow`, 2 body) nebo výměna dílu. Případ 011. Zjednodušení:
měřicí hrot na nožičce, ne na plošce.

Přerušená cesta `open_trace {component, pin}`: elektricky stejně jako studený
spoj, ale je v desce: výměna dílu ani přepájení nepomůže, opraví ji jen drátová
propojka „Wire bridge this pin“ (`Simulation::bridge`, 4 body; spraví i
studený spoj). Lupa ukáže prasklinu v cestě u plošky. Případ 013 (přerušené
napájení U5 po polité kávě, past pro toho, kdo jen vymění ROM).

**Adresní piny DRAM:** U10/U11 mají v datech i multiplexované adresní vstupy
A0–A7 (sítě MA0–MA7; pinout z datasheetu 41464, deska prohazuje A0 a A6).
Zaseknutý adresní pin (`stuck_pin` na A0–A7) vynutí ten bit v adrese řádku
i sloupce, ale jen v tom jednom čipu: paměť se zrcadlí, test RAM skončí dřív
(méně BYTES FREE) a text se objeví dvakrát. Případ 014 (U10 A7 trvale nízko).

**Zanesené kontakty (#146):** `dirty_contact {component, pin}` = zoxidovaný
kontakt konektoru nebo patice, elektricky jako studený spoj. Opraví ho
„Contact cleaner“ na dílu (`Simulation::clean_contacts`, 2 body), u čipu
v patici i jeho vytažení a vrácení. Přepájení ani propojka nepomůžou. Hrot na
konektoru měří stranu desky. Pole `sockets` v TOML zakázky říká, které čipy už
v paticích sedí. Zakázky 061–065. Sprej leží na stole mezi čisticími nástroji.

**RF modulátor (#133, `sim/modulator.rs`, `game/scripts/modulator.gd`):**
v plechovce M1 je obrazový zesilovač: emitorový sledovač pro jas (D2, Q2) a pro
barvu (Q1) a C6, který barvu přimíchá do kompozitu. Díly mají v datech desky
`inside = "M1"` a označení `M1-…`; dokud je víko zavřené, nejde je měřit ani
vyjmout (`set_lid`, 2 body, jen při vypnutém stroji). TV je na kompozitu: bez
jasu ukazuje šum (`Screen::NoSignal`), i když stroj běží a hraje, bez barvy je
obraz šedý (`Symptoms::colour`, `tv_frame`). Zakázky 066–069.
**Odhad:** schéma modulátoru pro 250469 jsme nenašli. Hodnoty jsou ze
servisního schématu 251696, stejné stupně mají i modulátory MD6; rozmístění
dílů v plechovce je vymyšlené a RF část se nesimuluje. Kvůli předpětí Q1
(R2 + R3) má +5 V proti GND 8,9 kΩ.

**Telefon (#150, `phone.gd`):** véčko na stole nahrazuje tlačítka Call Petr a
Return to customer. Kliknutím se otevře adresář: Petr (rada za 68 bodů) a
zákazník s náhodným jménem (uloží se s rozdělanou prací), který si buď přijde,
nebo reklamuje. Zákazník chce počítač vcelku (#151, `_in_pieces`): zapojená
klávesnice, žádný harness, víko na modulátoru a case. Prach nevadí. Tvar (#161)
je zlaté zaoblené véčko s krátkou anténkou (`Solids.slab`); červený displej na
víku ukazuje skutečné datum a čas z počítače hráče. Místo značky a loga nese
jméno hry.

**Joystick (#152, #156, `joystick.gd`):** tvarem podle Competition Pro, rozměry jsou
odhad a logo chybí. Patří do CN9 (port 1) nebo CN8 (port 2) a stahuje linky
CIA 1 k zemi, takže port 1 jako na skutečném stroji píše do klávesnice. Klik ho
vezme do ruky (#157; nezapojený se zapojí do portu 2, kde ho čeká většina her):
pak patří WASD, šipky a mezerník jemu, kolem základny svítí rámeček a pohled se klávesami
neposouvá. Pustí ho Escape nebo klik jinam. Porty nabízí pravé tlačítko. Bez
držení ho ovládají šipky a pravý Ctrl, když se nepíše na C64, a numerická
klávesnice vždy.

**Kazetová mechanika 1530 (#139, `tape.rs`, `datasette.gd`):** stojí vlevo
od disketovky (#155), konektor patří na CN3. Páska je řada pulzů: vlastní `.tap` (verze 0
a 1) ze Settings, jinak kazeta s našimi programy, nahraná stejně, jak nahrává
KERNAL. PLAY stáhne CASS_SENSE, program na portu P5 pustí motor a každý pulz
udělá hranu na /FLAG u CIA 1. Dekódování je věc KERNALu v počítači, takže LOAD
potřebuje hráčův originál (s ním jsme ho nezkoušeli); náš KERNAL jen točí motorem,
dokud je klávesa dole. Závady motoru (Q1, Q2, CR1) a kontaktů CN3 jsou na
páskách vidět, stejně jako signály na sondě a osciloskopu. Chybí SAVE,
převíjení je okamžité a počítadlo je odhad.

**Náhradní součástky (#134, `alternatives.rs`, `sim/alternatives.rs`):** menu
U9, U7, U4 a M1 má položku „Something else“: ARMSID (filtruje sám, C70/C71
nevadí), SwinSID Nano (hraje, ale registry nejdou číst), MOS 6581 na adaptéru
(tmavší filtr, hlasité samply; hrubý odhad), VIC-II Kawari (TV na HDMI, mimo
modulátor, vlastní barvy), EPROM s nočním KERNALem (náš v jiných barvách,
u hráčova originálu se změní tři bajty jen v paměti) a A/V deska místo celé
plechovky modulátoru. Závada, kterou náhrada obejde, se při vrácení
zákazníkovi nepočítá (`faults_that_matter`). Skutečný Kawari je určený pro
starší desky; ve hře pasuje i do 250469. Popisy jsou vlastní, zdroj faktů má
každá položka u sebe.

**Reset po zapnutí (#141):** `/RES` drží C43 přes RP3 (`reset_cycles`, asi
0,3 s po zapnutí), teprve pak se rozeběhne CPU; PHI2 běží už během resetu.
Osciloskop si jednorázový průběh od zapnutí pamatuje: časová základna
100 ms/dílek ukáže poslední zapnutí.

## Panel nástrojů

Pravý panel (`_build_tools_panel` v `main.gd`, issue #26) má jen
cartridge, pohledy a nastavení. Nástroje leží na stole.

Přístroje na stole (#79, `game/scripts/instruments.gd`): multimetr, osciloskop
a logická sonda stojí na stole místo v panelu. Klik na multimetr otevře pohled
(`meter_face.gd`) s displejem a otočným voličem; klik na zdířku vezme kabel a
další kliky na piny tam přesouvají červenou nebo černou sondu (černá je jinak
na GND, druhý klik na její zdířku ji tam vrátí). Černá jde připnout i na holý
uzemněný kov (#132): kryt cartridge portu, plechovku modulátoru, CN4, CN5 a
plošky GND; klik těsně vedle pinu se chytí nejbližšího. S černou na pinu ukazují V i
Ω rozdíl mezi sondami. Čtení stojí 1 bod, když se pohnula sonda nebo volič;
pak je displej živý zdarma (`RepairBench::meter`). Měření z menu pinu nastaví
i přístroj. Logickou sondu klik vezme do ruky, na pinu svítí podle úrovně.
Displej na stole i obrazovka osciloskopu ukazují totéž co pohledy.
Na podložce leží i lupa, termokamera, nos a čisticí nástroje (`TOOL_SPOTS`):
klik je vezme do ruky (nos hned očichá desku), Escape nebo „Tools away“ v menu
desky je vrátí. Skupiny `ON_TABLE` proto v panelu nejsou vidět, jejich tlačítka
drží jen stav zapnuto/vypnuto. Dotyk je v menu dílu.

Termokamera (#22) obarví všechny díly podle teploty (modrá 25 °C → azurová →
žlutá → červená 90 °C → bílá 120 °C+), štítek pod myší ukáže °C. Teploty se
mění v čase: `Simulation::run` každou ¼ s posune teplotu dílů k ustálenému
stavu (zapnuto) nebo k okolí (vypnuto) s časovou konstantou podle pouzdra
(`tau_s`: velké DIP 25 s, ROM/DRAM 15 s, logika 10 s, tranzistory 6 s;
odhady). Dotyk prstem bere teplotu „teď“. Tlačítko „Wait 30 s“ (1 bod) nechá
uběhnout půl minuty. Čas na stole běží i bez běžícího CPU.

Nos nad celou deskou (#82, `game/scripts/smell_map.gd`): na 10 s se nad deskou
objeví barevné obláčky podle druhu a síly pachu s legendou vlevo dole. Jsou
záměrně rozmazané a posunuté kousek vedle zdroje (pokaždé stejně): nos pozná
místo, ne díl. 1 bod; jeden díl jde očichat z jeho menu.

Čich (#29, `sim/smell.rs`): zkratovaný čip (zákazník ho pouštěl) nebo díl,
který byl na stole přes 150 °C, páchne spáleninou; zkratovaný či svodový
elektrolyt rybinou (elektrolyt); díl nad 90 °C horkým plastem, nad 55 °C
teplým prachem. Čichá se u vybraného dílu; pach souseda do 25 mm je cítit
slabě („from a neighbour“).

Lupa (#39): kulaté okno u myši se 4× zvětšením (druhá kamera ve stejném
světě, úzké fov podél paprsku myši). Kliknutí na díl s lupou ukáže viditelné
vady (`sim/inspect.rs`): prasklý spoj u pinu, vyboulený elektrolyt s
usazeninou, propálená pojistka, spálené místo na zkratovaném čipu, díl
zabarvený teplem (>150 °C). Mrtvý čip vypadá jako dobrý. 1 bod.

Panel obrazovky (#27): skupina VIEW v panelu nástrojů nebo F9 zapne plovoucí
panel s obrazem TV zpříma (bez perspektivy scény), 1,25× rámec VIC-II
384×272, tažením za titulek se přesouvá. Ukazuje totéž co TV ve scéně.
Zapnutí C64 ho otevře samo (#112) a vypnutí ho zase zavře, pokud ho neotevřel
hráč (#121). Pravé tlačítko na něm otevře kruhové menu:
zvětšení 2× a 4× (co se nevejde mezi boční panely, se ořízne a obrazem se dá
posouvat tažením), hlasitost po 10 % a ztlumení.

Okna a focus (#154): TV SCREEN, osciloskop, multimetr, telefon, díl v ruce
a Settings jsou okna (`_add_window` v `main.gd`). Focus má naposledy otevřené
nebo kliknuté: je vpředu, má oranžový rámeček a ostatní mají titulek šedý. Klik do scény
focus zruší, boční panely ho nemění. Když ho má TV SCREEN, píše klávesnice PC
na C64. Escape nejdřív ukončí psaní a okno nechá otevřené. TV SCREEN, který
otevřelo zapnutí stroje, focus nedostane, aby WASD dál posouvaly pohled.

Dílna (#153, `game/scripts/workshop.gd`): dubový stůl, vlevo police, vpravo
skříň, za stolem zeď s policemi a lampa na svorce. Nepořádek na nábytku staví
`clutter.gd`; `solids.gd` slévá tvary do jedné sítě na kus nábytku, takže stojí
jen pár vykreslení. Nic z toho nemá kolizní těleso. Kus nábytku, který se dostane mezi
kameru a to, na co se dívá, zmizí (`look_from`); lampa přitom svítí dál. Volná
místa na zdi pro plakáty (#137) jsou v `POSTER_SPOTS`. Hrnek, blok a cín na stole
jdou posouvat. Dub a omítku kreslí `tools/room_textures.py`. Hra je
čte přímo ze souborů, bez importu Godotu (`importer="keep"`), aby po `git pull`
nechyběly.

Světlo: 70 % dává místnost (ambient a dvě světla bez stínů), 30 % lampa se
stíny, změřeno na šedé kartě na podložce. OpenGL a prohlížeč přičítají světlo se
stíny v sRGB, proto má lampa pro ně vlastní energii (`LAMP_ENERGY_GL`). Po
změně světel přeměř oba renderery. Kužel světla je síť s vlastním shaderem.

Zapínání (#110, #122): menu vypínače SW1, konektoru CN7 i zástrčky v něm má „Power on/off“,
ale jen když je kabel zdroje zapojený, a také zapojení a odpojení zdroje
(`power_cable.gd`). Klávesnici stejně odpojí a zapojí menu konektoru CN1 (#118). Tlačítko v panelu MACHINE a menu desky kabel neřeší:
odpojený zdroj při zapnutí samy zapojí (za běžný bod).

Pracovní plocha (#113, `game/scripts/workspace.gd`): levé tažení za věc na
stole ji posune, jinde posouvá pohled. Deska C64, zdroj, disketová mechanika
kazetová mechanika, TV a lampa stojí pevně (`FIXED` ve `workspace.gd`), tažení za ně posouvá pohled. Věci se neotáčejí, nepřekrývají se a
nejdou položit na desku ani na zavřený počítač. Místa se ukládají do
`user://settings.cfg`, sekce `workspace`; vyjmuté díly se posouvat dají, ale
neukládají se. „Reset workspace“ v Settings vrátí vše na výchozí místa. Co
leží v cestě, uhne při zavření počítače do case dopředu nebo dozadu.
Uložená hra (#135, `game/scripts/save_game.gd`, `c64-hw/src/save.rs`): vteřinu
po každé změně se zapíše `user://progress.cfg`: rozdělaná zakázka (závady,
vyjmuté díly, patice, práce, rady Petra, měření, špína a co je vyčištěné)
a nejlepší hvězdičky za každou zakázku. V prohlížeči je `user://` úložiště
stránky (IndexedDB). Po spuštění hra pokračuje, kde skončila; stroj je vypnutý
a cartridge ani disketová mechanika nejsou zapojené. Poškozený nebo starý
soubor hra přeskočí a začne první zakázkou. Nový trvalý stav stroje patří do
`BenchState`.

Nový předmět na stole: kolizní těleso s metou `instrument` a záznam v
`item_home` v `main.gd`.

Escape (#103) odloží všechny nástroje v ruce: čisticí nástroj, lupu,
termokameru, logickou sondu, multimetr a osciloskop (sondy zůstanou na pinech). V režimu psaní nejdřív
ukončí psaní, otevřené kruhové menu jen zavře. Cartridge a harness zůstanou
zapojené.

## Body úsilí (effort)

Každá akce u stolu stojí body, 1 bod ≈ minuta práce technika: zapnutí 1,
měření multimetrem nebo sondou 1, výměna součástky podle počtu pinů k vypájení
(10 + piny/4, tedy PLA 26, CPU 20, DRAM 15; pojistka 5, zdroj 2), vrácení
neopraveného stroje zákazníkovi 15. Čtení dokumentace je zdarma.
Výměna se dá rozdělit na vyjmutí (vypájení ≈ polovina výměny) a osazení
(zbytek); čip v patici se vytáhne a zastrčí za 1 bod. Zapájení patice při
osazení stojí navíc 3 body (piny + usazení), další vyjmutí je pak levné.

Případ má **štědrý rozpočet**: dvojnásobek ideální cesty (20 bodů na diagnózu
plus výměny vadných dílů), lze ho přepsat klíčem `effort_budget` v TOML případu.
Překročení rozpočtu případ nezkazí, jen sníží hodnocení: 3 hvězdy do 60 %
rozpočtu, 2 do 100 %, 1 nad rozpočet. Hráč je tak odměněn za přemýšlení před
pájením, ale nikdy neuvízne. Rozpočet místo prostého sčítání bodů proto, že
hráč průběžně vidí, kolik mu zbývá, a ví, co je „dobrý výkon“.

### Nápověda „Call Petr“ (#80)

Když se hráč zasekne, zavolá Petrovi (tlačítko v sekci JOB). Každý případ má v
TOML seznam `[[hints]]` v pořadí dobrého postupu: `to` = vadný díl, ke kterému
rada vede, `done` = záznamy pracovního deníku, které dokazují, že krok už hráč
udělal, `say` = co Petr řekne. Poslední rada k dílu jmenuje opravu a `done`
nemá. `hints::advise` vybere první radu, kterou hráč ještě potřebuje: přeskočí
udělané kroky (pozdější krok u téhož dílu platí i za dřívější) a opravené díly.
Nová rada stojí `COST_HINT` = 68 bodů, tedy výměnu 4 čipů s 28 piny; to je
často víc než celý rozpočet, takže rada obvykle stojí hvězdy. Opakování a
„už je to opravené“ jsou zdarma. Nový případ musí mít rady ke každé závadě,
hlídá test.

## Dokumentace k dílům

`data/docs.toml` přiřazuje k dílům odkazy (datasheet, pinout, wiki, schéma,
servisní manuál, měření osciloskopem) podle textu `part`, takže nové díly
z dat desky dostanou odkazy bez změny kódu. **Jen odkazy**, nic se nekopíruje.
Test hlídá, že každý díl desky 250469 má aspoň jeden odkaz.

## Co umí první vertikální řez

- Případ 001: mrtvá PLA (U8) → LED svítí, černá obrazovka. Logická sonda ukáže,
  že sběrnice CPU pulzuje, ale výběr /KERNAL na U8 pinu 15 „plave“. (Na U4 pinu 22
  je klidná jednička: hradlo U3 čte plovoucí vstupy jako 1.)
- Případ 002: přerušená pojistka F1 → obraz OK, bez zvuku, chybí 9 V AC za pojistkou.
- Případ 003: vadná DRAM U11, zaseknutý D7 → černá obrazovka; diagnostická
  cartridge bliká 8× (podle deníku Retro Repairs).
- Případ 004: vadná znaková ROM U5 → rozsypané znaky (podle deníku breadbox64).
- Případ 005: vadný tranzistor Q3 (zvukový výstup SID) → bez zvuku, i když SID
  má 9 V a na pinu 27 signál je (podle homecomputerguy.de a schématu).
- Případ 006: mrtvý 74LS14 U23 v obvodu resetu → LED svítí, černá obrazovka,
  hodiny a VIC-II běží, ale /RES CPU (U6 pin 40) je trvale low. Řetězec podle
  schématu Rev B: C43 + RP3 → U23 pin 5/6 → 7406 U22 pin 1/2 (otevřený
  kolektor, pull-up RP6) → /RES. Mrtvý U22 reset naopak uvolní (pull-up).
- Případ 007: zkratovaný elektrolyt C66 (zásobník nábojové pumpy SID) → hra
  běží, bez zvuku; F1 i 9V UNREG v pořádku (proud omezí C45), C66, kolektor
  Q5 i pin 28 SID mají 0 V. Typická závada stárnoucích elektrolytů, ne jedna
  konkrétní zdokumentovaná oprava.
- Případ 008: zkrat uvnitř CIA U1 (VCC–GND) → zdroj na limitu 1,5 A, +5 V
  spadne na ~2 V, LED sotva svítí, žádný signál; U1 pálí, ostatní čipy
  studené. Typický druh závady, ne jedna konkrétní oprava.
- Případy 022–060 (39 zakázek) vycházejí z opravářských deníků, fór a
  servisních návodů; každý má v `sources` odkaz a v `background` přiznává, co
  je podle skutečné opravy a co vymyšlené. Pokrývají vypínač, zdroj, každý
  velký čip, reset, napájení SID, zvukovou cestu, matici klávesnice, sériový
  port, motor kazety a chyby po cizím pájení. Na úrovni Wizard se závady
  schovávají jedna za druhou (056–060). `tests/case_stories.rs` hlídá, že stroj
  ukazuje to, co říká zákazník, a že měření z Petrových rad vedou k závadě.
- Příznaky „Disk drive“ (`Simulation::disk_ok`: CIA 2, 7406 U22, piny PA3–PA7
  a kontakty CN4) a „Tape motor“ (`tape_motor`: Q1, Q2, CR1, R1, R3 a 9V
  UNREG) platí jen v READY. Přerušený R9 umlčí zvuk mezi SID a Q3. Ochranné
  diody sériového portu (CR9, CR11–CR17) deska zatím nemá, i když v denících
  patří k častým závadám. Závady závislé na teplotě také chybí.
- Kondenzátory (druh `capacitor`, piny `+`/`-`, parametry `uf`, `v_rated`):
  C63 (filtr 9V UNREG), C45 (čerpací) a C66 (zásobník) nábojové pumpy, C43
  (reset, parametr `pullup_ohms` = RP3). Závady `dried` (zbývá `remaining`
  kapacity → víc zvlnění), `leaky` (svod `ohms` → odběr I = U/R, pokles
  I/(n·C)), `short` (síť na 0 V; zkrat C63 spálí F1), `open`. Vyschlý C63
  srazí 9V UNREG na 2/π špičky, SID to ještě ustojí; s přerušeným C45 už
  stabilizátor vypadne. Svodový C43 (~1 kΩ) dělí RP3 pod práh 74LS14 → reset
  drží.
- Přístroje: multimetr DC/AC, logická sonda (low/high/pulsing/floating),
  diagnostická cartridge (běží na emulovaném CPU, obraz na TV).
- Výměna součástky jen při vypnutém stroji. Přepětí ze zdroje (> 5,7 V) při
  zapnutí zničí PLA, takže výměna PLA bez opravy zdroje nepomůže.
- Vyjmutí dílu (vypájení, vytažení z patice, odpojení zdroje), jen při
  vypnutém stroji. Vyjmutý díl v desce chybí (nic nedělá, na jeho pinech nic
  nenaměříš) a drží si své závady: vrátit lze tentýž kus, nebo osadit nový
  dobrý; u DIP čipů volitelně do nové patice. Na 250469 jsou z výroby všechny
  čipy zapájené (podle fotky desky), patice osazuje až hráč.
- Vypájené díly leží na stole za deskou, náhodně pohozené (#101), může jich tam být víc najednou
  (#88, `_sync_table` v `main.gd`); klik na díl na stole ho vezme do ruky,
  „Put it down on the table“ ho vrátí. Klik na prázdné místo v desce vybere
  díl k osazení. Odpojený zdroj zůstává stát na svém místě.
- Díl v ruce: detailní 3D náhled vpravo nahoře (vlastní malý svět ve
  SubViewport), otáčení levým tahem myši, zoom kolečkem; DIP s nožičkami,
  zářezem a tečkou u pinu 1, potisk dílu.
- 3D stůl: deska, díly jako kvádry s popisky, TV s emulovaným obrazem, LED.
  Tažení levou myší (#94, i WASD) posouvá scénu tak, že uchopený bod zůstává
  pod kurzorem; pravá myš otáčí. Výběr dílu kliknutím (platí až puštění
  tlačítka bez tažení), dvojklik plynule natočí kameru kolmo shora na díl a
  přiblíží ho na ~40 % výšky pohledu (#38). Kamera centruje scénu do části okna, kterou nezakrývá
  levý panel (posun `h_offset`, přepočítá se při změně velikosti okna).
- Kruhové menu (#99, `game/scripts/radial_menu.gd`): pravý klik bez tažení
  nabídne akce pro to, co je pod myší. Pin: měření, sonda osciloskopu,
  přeletování, drátová propojka, černá sonda. Díl: vypájet, vyměnit, dotknout
  se, přičichnout, lupa; vyjmutý díl vrátit nebo osadit nový, i do patice.
  Jinde celá deska: vypínač, otočení, termokamera, cartridge. Akce, které
  zrovna nejdou, jsou šedé a řeknou proč; výsledek se ukáže na místě menu.
  Levý panel tyhle akce už nemá.
- Čip v jiném C64 (#87, `Simulation::try_in_good_machine`): akce „Try in
  another C64“ v menu čipu ho zkusí ve zdravém stroji a vypíše obraz, zvuk a
  klávesnici. S čipem jdou jen jeho vlastní závady, ne studený spoj nebo
  přerušená cesta. Stojí 2 body, u zapájeného čipu navíc vypájení a osazení.
  Díl znovu zapájený do desky má čerstvé spoje, takže studený spoj zmizí.
- Čištění (#97, `game/scripts/cleaning.gd`): stlačený vzduch odfoukne prach,
  isopropyl ve spreji smočí místo na 30 s, kartáček a vatové tyčinky pak na
  mokrém místě berou mastnotu, saze a zaschlý elektrolyt. Kartáček nechá tenký
  film, tyčinka je malá, ale vezme všechno; hnědý laminát po sazích zůstane.
  S nástrojem v ruce levé tlačítko čistí místo posunu (mimo desku posouvá).
  Každá strana desky má masku zbylé špíny (1 mm na texel), kterou čtou shadery
  v `board_wear.gd`; prach na dílech čte stejnou masku shora. Vzetí a použití
  nástroje stojí 1 bod, alkohol, kartáček a tyčinky chtějí vypnutý stroj.
  Čištění desky nemá vliv na závady ani na hodnocení (kontakty čistí zvláštní
  sprej, #146). Každá zakázka přijde jinak špinavá (#145, `BoardWear.roll`):
  prach, mastnota, kruhy od kávy a kapky podle `dirt_seed`.
- Pojistka F1 (#91): skleněná, v držácích, drátek uvnitř; prasklá je vidět na
  pohled zdarma (`is_blown_fuse`). Zakázka 019: zkrat C63 za můstkem spálí
  každou novou pojistku, nejdřív vyměnit C63.
- Konektory (#89, `game/scripts/connectors.gd`, druh `connector`): klávesnice
  CN1, user port CN2, kazeta CN3, sériový port CN4, A/V CN5, cartridge port CN6
  se stínicím krytem, napájení CN7, joysticky CN8/CN9, LED CN10 a RF modulátor
  M1; vypínač SW1 má vlastní model. Zapojení ze schématu Rev B porovnané se
  sítěmi KiCad repliky; výšky a tvary jsou odhad podle fotek. Na kontaktech se
  dá měřit (`pad` = písmeno kontaktu, např. „C“), z desky je vyjmout nejde.
  Kontakt na síti, kterou simulace nemá, se jen pojmenuje („not simulated“).
- Příznaky v panelu MACHINE barevně: zelená = v pořádku, červená = vada.
  Tichý SID se zobrazí jako „SILENT“, protože u případu 002 (prasklá F1)
  C64 realisticky naběhne do READY a chybí jen zvuk (rozhodnutí k #25).

## Další kroky (návrh pořadí)

1. **Dokončit data desky 250469:** ~~elektrolyty C43, C45, C63, C66~~
   (hotovo; pozice zatím odhad, ověřit na fotce; C66 schéma 330 µF vs.
   rozpiska 470 µF), ~~zbylé keramické 0,1 µF (C28–C30, C34, C47, C79,
   C84) a R17 + C59~~ (hotovo ze schématu Rev B, pozice zatím odhad; C30 je
   na skenu popsaný „C70“; C48 na schématu není, R19 nejasný), pozice nových dílů z fotky, kompletní pinouty z datasheetů a pasivní součástky
   ze schématu 252312. Hotovo: logické čipy U3, U18, U21, U22, U23 (druh
   `logic`) a obvod resetu; C58 (+5 V), motor kazetofonu (Q1/Q2/CR1: P5
   v 1 = motor stojí, otevřený Q2 nebo mrtvé CPU = motor běží), TOD hodiny
   CIA (9 V AC → 560 Ω → CR6 3 V + C44 → U23 pin 1/2 → pin 19 obou CIA),
   napájení Super PLA (VSS 16/33/48, VDD 64); vypínač SW1 (druh `switch`, 9 V AC
   i +5 V; závada `open` = opotřebené kontakty), blokování C7, C35–C37, C39,
   C40, C55, C69; U21 zatím jen z rozpisky dílů, U23 na fotce
   bez čitelného popisku. Pozice podle fotek desky.
2. **Síťový model na úrovni součástek:** pasivní součástky (R, C, D), cesty a spoje
   jako prvky sítě, odpor a průchodnost pro multimetr, proudy a teploty
   (přehřívání). Hotovo: odporová síť `network.rs` (uzly = sítě, prvky =
   odpory dílů, nodální analýza) a ohmmetr „Ω“ při vypnutém napájení
   (zdroj odpojený, vypínač zapnutý). Rezistor je nový druh `resistor`
   (zatím R100); pojistka, kontakty vypínače, svodový či zkratovaný
   kondenzátor a zkratované polovodiče přidávají cesty, čipy a přechody
   diod jsou rozpojené. Rezistory ze schématu Rev B: R1, R3, R5, R9, R12,
   R14, R16, R100 a odporové sítě (druh `resistor_network`, společný pin
   `C`) RP3, RP4 (A12-A15), RP5, RP6 (pull-upy RESET/EXTRES), R101 v
   /CASRAM (logika bere CASRAM a CASRAM_D jako jeden signál), R17 (s C59
   RC klávesy RESTORE u U23 pin 11) a všechny piny odporových sítí. Chybí R19
   (sken neukazuje jasně druhý konec);
   R2 a R8 se na 8580 neosazují.
   Diodový test „Diode“ (oba směry proti GND): přechody `Junction`
   (zenerky, B-E/B-C tranzistorů, můstek, nábojová pumpa), měřicí proud
   1 mA, nad 2 V „OL“; čtení = nejmenší součet úbytků na cestě nebo I·R
   odporové sítě. Každý signálový pin čipu má přechod od GND (~0,55 V
   s červenou na GND). Měření mezi dvěma body: černý hrot je na GND, tlačítkem
   „Black → this pin“ se připne na vybraný pin; Ω a Diode pak měří mezi
   vybraným pinem (červený) a černým hrotem.
   Proudy a teploty (`sim/load.rs`): odporový model zátěže. Čip = odpor
   `nominal / i_ma` od napájecího pinu k GND (`i_ma`, u SID `i9_ma` pro
   +9 V; odhady, celkem ~0,5 A na +5 V), zkratovaný díl = jeho odpor pro
   ohmmetr (čip se závadou `short` = 1,5 Ω VCC–GND). Zdroj (PSU) má
   `r_int_ohms` a `i_limit_a` (1,5 A): nad limitem větev +5 V spadne na
   napětí, při kterém zátěž bere právě limit. Výkon dílu = U·I (u průchozího
   tranzistoru Q5 navíc úbytek C–E krát proud větve), teplota = 25 °C +
   P·θja (odhad podle pouzdra, přepsatelné `theta_ja`). Ampérmetr „A“ jen
   v sérii s přívodem zdroje (PSU pin +5 V); „Touch“ = zkouška prstem
   (studený / vlažný / teplý / horký / nejde udržet). Dál: zvlnění a proudy
   větve 9 V AC, ověřit odběry čipů proti datasheetům.
3. **Emulace:** ~~CPU 6510 na sběrnici se závadami, diagnostická ROM, vlastní
   KERNAL a znaková ROM~~ (hotovo, viz výše), ~~klávesnice~~ (hotovo). ~~jednoduchý
   monitor~~ (hotovo: v režimu psaní (F10) `M aaaa` vypíše 8 bajtů, `W aaaa xx` zapíše
   bajt, jinak „?“; BASIC zatím ne), ~~rolování~~ (hotovo: pod posledním řádkem
   se vstupní oblast, řádky 6–24, posune o řádek nahoru; úvodní text zůstává). ~~časování VIC-II po cyklech~~ (hotovo);
   ~~závady adresních linek DRAM~~ (hotovo), ~~zaseknuté datové piny
   VIC-II, SID a CIA~~ (hotovo: tyto čipy mají piny D0-D7 z datasheetů;
   zkratovaný výstup drží linku na celé sběrnici při každém přístupu CPU
   i VIC-II, dokud čip nevyjmeš; logická sonda ukáže linku trvale LOW/HIGH,
   obrazovka i diagnostická cartridge zůstanou černé; zakázka 016 SID D3).
   ~~zaseknuté adresní piny ROM~~ (hotovo: U4 A0-A12 podle 23128, U5 A0-A11
   podle 2332; vadný vstup čte ROM z jiné adresy, `ChipLink.line_mask`;
   KERNAL spadne, znaková ROM kreslí sousední znaky, zakázka 017 „SEAEY/“).
   ~~rozpojená datová nožička I/O čipů~~ (hotovo: `Wiring.io_data_open`;
   čip ten bit nebudí, jeho vstup čte 1 při zápisu i u VIC-II při každém
   načtení z paměti; diagnostická cartridge hlásí CIA/SID BAD, u VIC-II
   kreslí špatné znaky; zakázka 018 studený spoj U7 D3).
   ~~Pin A13 u U4~~ (hotovo: na desce vede na A14); ~~zvuk ze SID~~
   (hotovo), ~~filtr SID, ring modulace a hard sync~~ (hotovo: stavově
   proměnný filtr se dvěma integrátory, jejichž zisk určují kondenzátory
   C70/C71 na pinech CAP1A/B a CAP2A/B, 22 nF podle schématu Rev B a
   rozpisky; mezní kmitočet ~ 1/C, lineární křivka 8580 30 Hz–12 kHz;
   rozpojený C = pár pF parazitní kapacity, zkrat = integrátor nic neudrží,
   svod = ztrátový integrátor). Vadný filtrový kondenzátor dává příznak
   zvuku „filter“ (hraje, ale tence), SID test cartridge má krok FILTER
   (dolní propust s rezonancí přeladěná 30 Hz–1,5 kHz a zpět), zakázka
   015. ~~Čtení OSC3/ENV3~~ (hotovo: syntéza SID žije na sběrnici a při
   každém zápisu nebo čtení $D41B/$D41C se dotaktuje na aktuální cyklus;
   POTX/POTY bez pádel čtou $FF). Diagnostická cartridge má řádek
   „SID $D41B-$D41C“: hlas 3 při hlasitosti 0, OSC3 se musí hýbat, test bit
   ho drží na 0, ENV3 vyjede na $FF a spadne na 0. Mrtvý SID je tak BAD
   i bez poslechu.
4. ~~**Osciloskop**~~ (hotovo v1, `sim/scope.rs`; #95: dvě sondy, žlutá a
   modrá, `game/scripts/probes.gd`). Dokud je osciloskop otevřený, klik na
   pin (nebo volba v seznamu pinů) přesune vybranou sondu, za každý změněný
   pin 1 bod; otevření, zavření a návrat na stejný pin jsou zdarma. Sondy
   visí ve 3D na pinu, i na obrácené desce; vyjmutý díl svou sondu shodí.
   Dva průběhy sdílejí obrazovku nad sebou, 0 V značí šipka vlevo.
   Obrazovka je plovoucí, 10×8
   dílků, časová základna 10 ms–100 ns/dílek, V/dílek automaticky, živě 5×
   za sekundu. Spouští se sestupnou hranou; žlutá sonda spouští i modrou, takže
   oba kanály ukazují stejný okamžik (`scope_triggered`). **Každá nožička každého
   čipu a kontakt každého konektoru má v datech desky pin** (hlídá to test ve hře
   proti KiCad replice) a něco ukazuje. Číslicové linky kreslí skutečný záznam:
   posledních 19 656 cyklů sběrnice a posledních 4096 změn portů a přerušení.
   Jádro počítá celé cykly, poloha hrany uvnitř cyklu (/RAS, /CAS, multiplex
   MA0–MA7, půlcyklus VIC-II) je podle obvyklého časování C64; BA a AEC jsou
   skutečný záznam z VIC-II (špatné řádky i sprity, `Vic::bus_log`), CPU na nich
   opravdu stojí a cykly sběrnice jsou na svém místě v řádku. Jen adresy a data
   přístupů VIC-II jsou náhodné bity. SYNC/LUM, COLOR a kompozit kreslí obraz z TV po
   řádcích. **Odhady k ověření měřením:** úrovně videa, krystal U20, klidové
   napětí CAP1/CAP2 a EXT IN na SID. Vývody bez cesty (N.C.) plavou i ve hře.
   Zaseknutý řídicí pin drží celou síť; čip s utrženým nebo zaseknutým řídicím
   pinem (/CS, R/W, PHI2, /RAS…) nepracuje (`sim/signals.rs`). Zaseknuté /IRQ
   nebo /NMI je vidět na pinech, běžící program ho zatím nepocítí.
   Dále: 9 V AC sinus 50 Hz, výstup můstku pila zvlnění 100 Hz (vyschlý C63 ji
   zvětší), ostatní napájení rovně, hodiny PHI0/PHI2/DOTCLK/COLORCLK
   obdélník se skutečnou frekvencí, plovoucí vstup ~1,4 V se šumem. Rychlejší signál než sloupec =
   obálka. Na AUDIO (SID pin 27), Q3_BASE a AUD_OUT je skutečný výstup SID
   za posledních 100 ms na stejnosměrném posunu.
5. **Fotky dílů jako textury** (vlastní fotky, evidované v `THIRD_PARTY.md`).
   Hotovo napojení: `part_textures.gd`, seznam `game/textures/parts/parts.cfg`,
   ořez `tools/part_photo.py`, postup v `docs/textures.md`. Chybí samotné fotky.
6. ~~**Web:** export pro prohlížeč~~ hotovo, viz [packaging.md](packaging.md#web)
   a [hosting.md](hosting.md).

## Vývoj lokálně

```
cargo test --workspace                       # jádro
cargo build -p repr-godot                    # knihovna pro Godot
godot --headless --path game --import        # jednou: zaregistruje rozšíření
godot --path game                            # spustí hru
godot --headless --path game -s res://tests/run_tests.gd   # integrační testy
```

Nebo vše najednou (pull, testy, build, import, Godot testy, smoke test):

```
scripts/dev-build.sh            # připraví hru k testování
scripts/dev-build.sh --run      # ... a rovnou ji spustí
scripts/dev-build.sh --install-godot   # chybí-li Godot, stáhne ho do ~/.local
```

Potřeba: Rust stable, Godot 4.5 nebo novější (testováno na 4.8).

Balíčky pro hráče (Linux, Windows, macOS, web): `scripts/package.sh`, návod v
[packaging.md](packaging.md).

## Známé problémy

- Headless editor (`--import`) s načteným rozšířením spadne (SIGSEGV) **až při
  ukončení**, po úspěšném importu. Děje se na Godotu 4.7.2 i 4.8 s godot-rust 0.5.6;
  samotné testy a hra běží. CI návratový kód importu toleruje a ověřuje, že se
  rozšíření zaregistrovalo. Prověřit / nahlásit upstream.
