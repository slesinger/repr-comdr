# Hosting webové verze na hondani.com/repr-comdr

Webová verze je složka statických souborů. Na serveru nepotřebuje PHP, Node ani
databázi, stačí běžný webhosting. Hra pak běží na `https://hondani.com/repr-comdr/`.

## Jak je to na hondani.com (Vercel)

Web `hondani.com` je složka `public/` v repozitáři
[slesinger/doom](https://github.com/slesinger/doom). Vercel ho nasadí po každém
pushi do jeho `master`. Hra v něm není uložená, stáhne se při nasazení:

1. Workflow [„Web“](../.github/workflows/web.yml) v tomto repozitáři hru sestaví
   a dá ji do větve `web-dist` (vždy jediný commit, bez historie). Spouští se
   ručně (*Actions → Web → Run workflow*, větev `main`) nebo tagem `v*`.
2. Vercel při nasazení webu spustí `tools/fetch-repr-comdr.sh` z repozitáře
   `doom`. Ten větev `web-dist` stáhne do `public/repr-comdr/`. Když se to
   nepovede, nasazení skončí chybou a na webu zůstane předchozí verze.

**Nová verze hry:** spusť workflow „Web“ a pak ve Vercelu *Deployments → poslední
nasazení → Redeploy*. Druhý krok jde zautomatizovat: ve Vercelu *Settings → Git →
Deploy Hooks* vytvoř hook pro větev `master` a jeho adresu ulož tady na GitHubu do
*Settings → Secrets and variables → Actions* jako `VERCEL_DEPLOY_HOOK`.

**Heslo:** hra na webu je za heslem, zbytek `hondani.com` je veřejný. Hlídá ho
`middleware.js` v repozitáři `doom`, prohlížeč se zeptá sám a na jméně nezáleží.
Heslo je ve Vercelu v *Settings → Environment Variables* jako
`REPR_COMDR_PASSWORD` (prostředí Production). Po změně je potřeba *Redeploy*. Bez
nastaveného hesla se hra nespustí nikomu (chyba 503). Vestavěné *Password
Protection* Vercelu by zamklo celý web a je jen v placeném tarifu.

Heslo chrání jen tuto adresu. Dokud je repozitář hry veřejný, jde sestavená hra
stáhnout z větve `web-dist`.

**Načítání:** stránka hry je naše (`game/web/shell.html`), ne ta z Godotu. Stahuje
velké soubory najednou a zabalené (`*.gz`, asi 12 MB), ukazuje průběh a zmizí,
až hra nakreslí první obraz (`_show_in_page` v `main.gd`). Velikosti souborů do
ní doplní `pack_web` v `scripts/package.sh`. Prohlížeč bez `DecompressionStream`
stáhne nezabalené soubory. Když hra přijde o grafiku, stránka to napíše.

HTTPS, typ `.wasm` i `Cache-Control` nastavuje Vercel sám. Zbytek návodu je pro
jiný hosting, platí z něj ale i kontrola v části 4 a poznámky o ROM.

## 1. Sestavit balíček

```
scripts/package.sh web              # build/dist/repr-comdr-<verze>-web.zip
```

Příprava počítače (Rust nightly, emsdk 3.1.74) je v [packaging.md](packaging.md).
Balíček má asi 25 MB, po rozbalení asi 55 MB (velké soubory jsou v něm dvakrát,
i zabalené). Hráč stahuje asi 12 MB.

## 2. Nahrát na server

1. Rozbal zip. Uvnitř je jedna složka `repr-comdr-<verze>-web`.
2. V kořeni webu (`public_html`, `www` nebo `/var/www/hondani.com`) založ složku
   **`repr-comdr`**.
3. Nahraj do ní **obsah** rozbalené složky, ne složku samotnou. `index.html` musí
   ležet přímo v `repr-comdr/`. FTP klient musí přenášet binárně.

S přístupem přes SSH (uživatele a cestu uprav podle svého hostingu):

```
unzip build/dist/repr-comdr-*-web.zip -d /tmp/web
rsync -av --delete /tmp/web/repr-comdr-*-web/ UZIVATEL@hondani.com:/var/www/hondani.com/repr-comdr/
```

`--delete` smaže v cílové složce vše, co není v balíčku. Zkontroluj proto cestu,
nebo to nejdřív pusť s `-n` (jen vypíše, co by udělal).

Soubory nepřejmenovávej, `index.html` je hledá pod jejich jmény. `LICENSE` a
`THIRD_PARTY.md` nech na serveru, licence použitých částí to vyžadují.

## 3. Nastavit server

| Co | Proč |
|----|------|
| HTTPS | Bez něj prohlížeč některé funkce vypne a hra se nemusí spustit. |
| `.wasm` jako `application/wasm` | Jinak se hra načítá pomaleji a v konzoli je varování. |
| Soubory `.gz` posílat bez `Content-Encoding` | Rozbaluje je stránka sama. |
| Komprese `.wasm`, `.js`, `.pck` | Hlavně pro prohlížeče, které `.gz` rozbalit neumí. |
| `Cache-Control: no-cache` | Jména souborů se mezi verzemi nemění. Prohlížeč se zeptá, zda je soubor nový, a nezměněný znovu nestahuje. |

Hlavičky COOP/COEP potřeba **nejsou**, hra je sestavená bez vláken.

### Apache (většina webhostingů)

Soubor `.htaccess` do složky `repr-comdr/`:

```apache
AddType application/wasm .wasm
AddType application/octet-stream .pck

<IfModule mod_deflate.c>
  AddOutputFilterByType DEFLATE application/wasm application/octet-stream
  AddOutputFilterByType DEFLATE text/html text/javascript application/javascript
</IfModule>

<IfModule mod_headers.c>
  Header set Cache-Control "no-cache"
</IfModule>
```

`rsync --delete` by `.htaccess` při další aktualizaci smazal, přidej proto
`--exclude .htaccess`.

### nginx

Do bloku `server { … }` pro hondani.com:

```nginx
location = /repr-comdr { return 301 /repr-comdr/; }

location /repr-comdr/ {
    root /var/www/hondani.com;      # soubory jsou v /var/www/hondani.com/repr-comdr/
    index index.html;
    types {
        text/html                html;
        text/javascript          js;
        application/wasm         wasm;
        application/octet-stream pck;
        image/png                png;
        text/plain               txt md;
    }
    gzip on;
    gzip_types text/javascript application/wasm application/octet-stream;
    add_header Cache-Control "no-cache";
}
```

Pak `sudo nginx -t && sudo systemctl reload nginx`.

## 4. Zkontrolovat

Na hondani.com přidej ke každému `curl` přepínač `-u x:HESLO`, bez něj vrátí 401.

```
curl -sI https://hondani.com/repr-comdr/                   # 200
curl -sI https://hondani.com/repr-comdr/index.wasm         # Content-Type: application/wasm
curl -s -o /dev/null -w '%{size_download}\n' -H 'Accept-Encoding: gzip' \
  https://hondani.com/repr-comdr/index.side.wasm           # s kompresí výrazně méně než 36 MB
```

Potom hru otevři v prohlížeči: má naběhnout stůl s deskou, jít zapnout stroj a po
prvním kliknutí hrát zvuk (dřív ho prohlížeč nepustí).

| Příznak | Příčina |
|---------|---------|
| 404 na `index.js` nebo `index.wasm` | Nahraná je celá složka místo obsahu, nebo adresa bez lomítka na konci. |
| Načítání se zastaví, v konzoli je chyba WebAssembly | Soubor se nenahrál celý. Porovnej velikosti a nahraj znovu. |
| Po aktualizaci běží stará verze | Chybí `no-cache`. Pomůže Ctrl+Shift+R, za CDN i vymazání její cache. |
| „incomplete“ nebo chyba rozbalení | Server posílá `.gz` s `Content-Encoding`, nebo se nenahrály všechny soubory. |
| Hláška o WebGL 2 | Starý prohlížeč nebo vypnutá grafická akcelerace. |

## 5. Aktualizace

Sestav nový balíček a nahraj ho přes starý. Kterou verzi server nabízí, ukáže
`https://hondani.com/repr-comdr/VERSION.txt`.

## ROM a data hráčů

- Balíček neobsahuje ROM ani jiný software Commodore. **Nenahrávej je na server**,
  tím bys je veřejně šířil.
- Hráč si v *Settings* vybere vlastní soubory. Zůstanou v úložišti jeho prohlížeče
  (IndexedDB) a na server se neposílají.
- Úložiště patří celé doméně. Jiné stránky na `hondani.com` se k němu technicky
  dostanou a smazání dat webu ho vymaže.
