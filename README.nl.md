<p align="center">
  <img src="logo-circle.png" width="72" alt="">
</p>

<h1 align="center">WinPoint</h1>

<p align="center">
  <strong>Een bureaublad in de stijl van Windows 11 voor GNOME, in Rust en GTK 4</strong>
</p>

<p align="center">
  <a href="https://github.com/roboburr/WinPoint/releases/latest"><img src="https://img.shields.io/github/v/release/roboburr/WinPoint" alt="Nieuwste uitgave"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="Licentie: MIT"></a>
  <img src="https://img.shields.io/badge/GNOME-50%20%7C%2051-4A86CF?logo=gnome&logoColor=white" alt="GNOME 50 | 51">
  <img src="https://img.shields.io/badge/Ubuntu-26.04%20%7C%2026.10-E95420?logo=ubuntu&logoColor=white" alt="Ubuntu 26.04 | 26.10"><br><br>
  <a href="#video">Video</a> · <a href="#schermafbeeldingen">Schermafbeeldingen</a> · <a href="#mogelijkheden">Mogelijkheden</a> · <a href="#installeren">Installeren</a> · <a href="#bouwen-vanuit-de-broncode">Bouwen</a> · <a href="README.md">English</a>
</p>

WinPoint geeft GNOME 50 en 51 een taakbalk, Startmenu, snelle instellingen, meldingencentrum en bureaublad in de stijl van Windows 11, met een eigen Verkenner, Instellingen en Taakbeheer. Een GNOME Shell-extensie koppelt het aan GNOME; de rest is native GTK 4 en Rust.

<p align="center">
  <img src="docs/screenshots/start.png" width="860" alt="WinPoint op GNOME 50: Start geopend boven de taakbalk, over de Lotus-achtergrond">
</p>

## Video

<p align="center">
  <a href="https://www.youtube.com/watch?v=JrkwW5MY8tM"><img src="https://img.youtube.com/vi/JrkwW5MY8tM/maxresdefault.jpg" width="720" alt="Video: WinPoint 1.0, een bureaublad in de stijl van Windows 11 voor Linux (YouTube, één minuut)"></a><br>
  <sub>▶ <a href="https://www.youtube.com/watch?v=JrkwW5MY8tM">Bekijk WinPoint 1.0 in één minuut op YouTube</a></sub>
</p>

## Schermafbeeldingen

<table>
  <tr>
    <td align="center" width="50%"><img src="docs/screenshots/desktop.png" width="100%" alt="Het bureaublad met pictogrammen en de taakbalk"><br><sub><b>Bureaublad</b> met pictogrammen en de taakbalk</sub></td>
    <td align="center" width="50%"><img src="docs/screenshots/winx.png" width="100%" alt="Het Win+X-menu boven de Startknop"><br><sub><b>Win+X-menu</b>: rechtsklik op Start</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/quick-settings.png" width="100%" alt="De snelle instellingen"><br><sub><b>Snelle instellingen</b></sub></td>
    <td align="center"><img src="docs/screenshots/notifications.png" width="100%" alt="Meldingencentrum en agenda"><br><sub><b>Meldingen en agenda</b></sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/task-view.png" width="100%" alt="Taakweergave met drie vensters"><br><sub><b>Taakweergave</b>: Alt+Tab</sub></td>
    <td align="center"><img src="docs/screenshots/explorer.png" width="100%" alt="Verkenner in de persoonlijke map"><br><sub><b>Verkenner</b> met tabbladen</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/settings.png" width="100%" alt="Instellingen, pagina Persoonlijke instellingen"><br><sub><b>Instellingen</b>: Persoonlijke instellingen</sub></td>
    <td align="center"><img src="docs/screenshots/task-manager.png" width="100%" alt="Taakbeheer, pagina Prestaties"><br><sub><b>Taakbeheer</b>: Prestaties</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/calendar.png" width="100%" alt="De Agenda-app, maandweergave"><br><sub><b>Agenda</b>: maandweergave</sub></td>
    <td align="center"><img src="docs/screenshots/light.png" width="100%" alt="Start in het lichte thema"><br><sub><b>Licht thema</b></sub></td>
  </tr>
</table>

## Mogelijkheden

- **Taakbalk**: vastgemaakte en geopende apps met groepering en jump lists, pictogrammen in het systeemvak, klok, gecentreerd of links uitgelijnd, desgewenst automatisch verbergen. Met meer dan één beeldscherm krijgt elk scherm een eigen taakbalk met de apps die daar geopend zijn, zoals in Windows 11.
- **Start**: vastgemaakte apps, Alle apps, aanbevolen bestanden, en zoeken in apps, instellingen, bestanden en op internet.
- **Snelle instellingen**: Wi-Fi, Bluetooth, vliegtuigmodus, nachtlampje, donkere modus, niet storen, helderheid, volume en mediabediening.
- **Meldingencentrum** met pop-upmeldingen en een maandagenda.
- **Win+X-menu** en **taakweergave**.
- **Bureaublad** met Deze pc, Prullenbak, je eigen bestanden, contextmenu's, hernoemen en slepen.
- **Matglas** met de vervaging van GNOME Shell zelf, en Windows 11-vensterknoppen voor je andere GTK-apps.
- **Apps**: Verkenner (ook het venster voor openen en opslaan in apps die de desktopportal gebruiken), Instellingen, Taakbeheer, Alles (direct zoeken in bestanden, naar het voorbeeld van [Everything](https://www.voidtools.com/) van voidtools), Schijven, Standaard-apps, App-installatieprogramma (AppImage, DEB, Flatpak, Snap) en Agenda.
- **Nederlands en Engels**, op elk moment om te schakelen, los van de taal van GNOME.
- **Sneltoetsen**: de Windows-toets opent Start, Alt+Tab de taakweergave en Ctrl+Alt+Delete Taakbeheer.

Instellingen bevat de GNOME-functies voor beeldscherm, geluid, muis, touchpad, toetsenbord, toegankelijkheid, netwerk, accounts en privacy in pagina’s in Windows-stijl. Wijzigingen respecteren beheerde instellingen; aanvullende bediening verschijnt alleen als de hardware of dienst beschikbaar is.

## Vereisten

- Een Wayland-sessie op Ubuntu 26.04 LTS (GNOME Shell 50), Ubuntu 26.10 (GNOME Shell 51) of Omarchy 4.6.1 (Hyprland 0.57.2-12.1), op x86-64 of ARM64.
- Internettoegang voor de benodigde pakketten, vrije schijfruimte voor het bouwen en toestemming om ontbrekende systeempakketten toe te voegen. WinPoint gebruikt Python 3.11 of nieuwer, Rust 1.92 of nieuwer, Cargo en de ontwikkelbestanden van GTK 4.22 of nieuwer. De grafische installatie gebruikt Python met PyGObject en GTK 4, die Ubuntu standaard installeert. Zonder die onderdelen bouwt de wizard zichzelf met een C-compiler.
- FFmpeg maakt videominiaturen mogelijk. Het App-installatieprogramma kan PackageKit, Flatpak en snapd gebruiken.

## Installeren

Download [de nieuwste versie](https://github.com/roboburr/WinPoint/releases/latest). Gebruik je WinPoint al? Lees dan eerst hoe je [eenmalig overstapt](#bijwerken).

Beide processortypen gebruiken dezelfde bestanden. Start de installatie als gewone gebruiker en geef desgevraagd toestemming om systeempakketten toe te voegen. Je computer bouwt WinPoint zelf. De eerste keer kan dat lang duren en enkele GiB aan schijfruimte kosten.

- Voor de **grafische installatie** download je `WinPoint-Installer.sh`. In WinPoint 1.0.0 of nieuwer dubbelklik je op het script in Verkenner en kies je **Uitvoeren**. Download in oudere versies van WinPoint de [installatiesnelkoppeling](https://winpoint.nl/WinPoint-Installer.desktop), open deze in Verkenner en kies **Starten toestaan**. Bij een eerste installatie op Ubuntu klik je in Bestanden met de rechtermuisknop op het script, kies je **Eigenschappen** en zet je **Uitvoerbaar als programma** aan. Klik daarna met de rechtermuisknop op het script en kies **Als programma uitvoeren**. Je kunt ook `sh ./WinPoint-Installer.sh` uitvoeren in een terminal in de downloadmap. De wizard opent meteen en installeert nog niets. Kies **Installeren** om WinPoint te downloaden en te bouwen. De wizard vraagt dan één keer toestemming om de bouwpakketten toe te voegen.
- Wil je **via de terminal** installeren? Voer `sh ./install.sh` uit in de map met het [losse installatiescript](tools/quickinstall/install.sh). Beide scripts controleren het nieuwste stabiele bronpakket aan de hand van de SHA-256-waarde op GitHub en het bijgeleverde controlebestand.
- Voor een **handmatige installatie** download je `winpoint-<versie>-source.tar.gz` en het bijbehorende `.sha256`-bestand. In de automatisch aangemaakte archieven van GitHub ontbreekt `SOURCE.json`. Controleer het archief vóór het uitpakken met `sha256sum -c` en de naam van het controlebestand. Het voorbeeld hieronder volgt de versie van deze broncode. De uitgavenotities geven de opdracht voor jouw download.

```bash
cd "$(xdg-user-dir DOWNLOAD)" && tar -xzf winpoint-1.0.12-source.tar.gz && ./winpoint-1.0.12/scripts/install.sh
```

**Op Omarchy** kies je na de installatie **WinPoint starten** of open je **WinPoint opstarten** in het appmenu. Via **Instellingen › Apps › Opstarten** kies je of WinPoint automatisch start. Meld je af en weer aan om de wijziging toe te passen.

**Op Ubuntu** installeert het script WinPoint in `~/.local` en voegt het **WinPoint** toe aan het inlogscherm. Meld je af en kies **WinPoint** via het tandwiel rechtsonder. Kies daar **Ubuntu** om je gewone bureaublad en dock te gebruiken.

Het installatieprogramma volgt de taal en regio van je systeem. Je kunt de taal later wijzigen via **Instellingen › Tijd en taal › Taal en regio**.

### Bouwtijd en opslag

Het installatieprogramma kiest één tot zes gelijktijdige bouwtaken op basis van de beschikbare processorkernen en het beschikbare werkgeheugen. Het rekent met ongeveer 3 GiB per taak en houdt waar mogelijk 1,5 GiB vrij voor de rest van het systeem. Dit is een schatting. Met `WIN11_BUILD_JOBS=1` beperk je het bouwen tot één taak.

De lokale build gebruikt het geoptimaliseerde releaseprofiel zonder link-time-optimalisatie. Hierdoor kost het opnieuw linken bij updates minder tijd. De programma’s behouden de releaseoptimalisaties en het verwijderen van debugsymbolen.

WinPoint bewaart het Cargo-register, de broncode op vaste paden en de lokale bouwresultaten in `$XDG_CACHE_HOME/winp-gnome/source-build` (meestal `~/.cache/winp-gnome/source-build`). Bij updates en nieuwe pogingen kan het deze bestanden hergebruiken. Als je WinPoint volledig verwijdert en er geen bouwtaak actief is, wordt deze aparte cache opgeruimd.

### Automatisch herstel van Acrylic op Omarchy

Tijdens de installatie bouwt je computer de Acrylic-plug-in voor je geïnstalleerde Hyprland-versie. Als Hyprland verandert, Acrylic weigert of tijdens het laden stopt, start WinPoint bij de volgende aanmelding met gewone vervaging. Op de achtergrond probeert WinPoint de plug-in één keer opnieuw te bouwen. Je krijgt een melding zodra hij klaarstaat voor de volgende aanmelding. Mislukt het bouwen, dan kun je wachten op een passende WinPoint-update. Extra titelbalken en het uitlijnen met de muis zijn intussen beperkt.

Met `~/.local/bin/winpoint-hyprland --acrylic-status` zie je de reden. Ook vanuit een tekstconsole kun je Acrylic overslaan met `~/.local/bin/winpoint-hyprland --safe-mode` of bij de volgende aanmelding opnieuw proberen met `~/.local/bin/winpoint-hyprland --retry-acrylic`.

## Bijwerken

**Gebruik je 0.9.50 of een oudere versie?** Open **Instellingen › Update en herstel**, klik zo nodig op **Controleren op updates** en kies **Downloaden en installeren**. Vanaf WinPoint 0.9.0 opent dan de gecontroleerde grafische installer. Heeft je versie geen updater of vraagt die om een handmatige installatie, voer dan het nieuwe grafische installatieprogramma één keer uit over je bestaande installatie. Sluit alle andere WinPoint-apps en kies **WinPoint pauzeren en installeren** als de wizard dat aanbiedt. De werkbalk wordt tijdens de installatie gepauzeerd en keert terug als je de installatie annuleert of als de installatie mislukt voordat de overstap is afgerond. Kan WinPoint niet veilig worden gepauzeerd, meld je dan af en kies Ubuntu bij het inloggen, of stop op Omarchy WinPoint met `~/.local/bin/winpoint-hyprland --off`. Probeer het daarna opnieuw. Meld je na een geslaagde installatie af en weer aan.

Het installatieprogramma verplaatst je instellingen en afspraken naar de nieuwe mappen `winp-gnome` en `winp-gnome-calendar`. Als de oude en de nieuwe map allebei gegevens bevatten, stopt het en toont het de paden. Bewaar beide exemplaren totdat je de inhoud hebt gecontroleerd.

Vanaf 0.9.51 vind je nieuwe versies via **Instellingen › Update en herstel**. WinPoint controleert het bronpakket en bouwt de update op je computer. Volg de melding om WinPoint opnieuw te starten of om je af en weer aan te melden. Zijn er wijzigingen aan systeembestanden of ontbreken er bouwpakketten, voer dan het nieuwste installatieprogramma uit. Je kunt de dagelijkse controle uitzetten onder **Geavanceerde opties**.

Bekijk de [changelog](CHANGELOG.md) of [alle gepubliceerde versies](https://winpoint.nl/changelog.html).

## Verwijderen

Meld je op **Ubuntu** eerst af bij WinPoint. Kies op het inlogscherm je naam, kies **Ubuntu** via het tandwiel rechtsonder en meld je aan. Op **Omarchy** kun je in Hyprland blijven.

Open een terminal en voer deze opdracht uit.

```bash
~/.local/bin/winpoint-uninstall
```

Vul het wachtwoord van een beheerder in als daarom wordt gevraagd. Het programma verwijdert de bestanden van WinPoint en de integratie met je bureaublad. Komen de balk of de meldingen op Omarchy niet terug? Meld je dan af en weer aan.

Je instellingen (`~/.config/winp-gnome`) en je afspraken in Agenda (`~/.local/share/winp-gnome-calendar`) blijven behouden. Wil je ook deze gegevens wissen, verwijder dan die mappen en `~/.cache/winp-gnome`.

WinPoint 0.9.0 heeft geen `winpoint-uninstall`. Werk die versie eerst bij of voer `./scripts/uninstall.sh` uit in de uitgepakte map van een nieuwere versie.

## Bouwen vanuit de broncode

Met de opdrachten hieronder bouw je een kopie uit Git. Officiële bronarchieven starten hun eigen bouwstap automatisch.

De standaard [stable-branch](https://github.com/roboburr/WinPoint/tree/stable) volgt de laatste geteste release. Ontwikkeling en bijdragen lopen via `main`. Een geïnstalleerde WinPoint-versie controleert op gepubliceerde stabiele releases.

Zie [de releaseprocedure](docs/RELEASING.md) voor publicatie en het gelijktijdig bijwerken van winpoint.nl.

Om de code zelf te bouwen op Ubuntu heb je Rust 1.92 of nieuwer en de ontwikkelbestanden van GTK 4 nodig.

```bash
sudo apt install git build-essential pkg-config cargo libglib2.0-dev libgdk-pixbuf-2.0-dev libgtk-4-dev libwebkitgtk-6.0-dev libarchive-dev
git clone --branch main https://github.com/roboburr/WinPoint.git
cd WinPoint
cargo fetch --locked
cargo fetch --locked --manifest-path native/Cargo.toml
./scripts/build.sh
./scripts/install.sh
```

`build.sh` bouwt offline; daarom halen de twee `cargo fetch`-regels eerst de crates op. De programma's komen in `target/release`, waar de installer ze vindt. Heb je `CARGO_TARGET_DIR` gezet, geef de installer die map dan mee: `WIN11_BUILD_DIR="$CARGO_TARGET_DIR/release" ./scripts/install.sh`. Voor deze rechtstreekse bouwopdracht staat `WIN11_BUILD_JOBS` standaard op twee taken.

## Zo werkt het

Een GNOME Shell-extensie start `winp-shell`, één GTK 4-proces voor de taakbalk, Start, de flyouts en het bureaublad, en regelt de plaats van de vensters, het matglas en de sneltoetsen. Een Rust-backend geeft de shell via een lokale JSON-API toegang tot apps, instellingen, het systeemvak, meldingen, geluid, netwerk, energie en bestanden; elke app is een eigen GTK 4-proces. De extensie draait alleen in de WinPoint-sessie; je Ubuntu-sessie laadt haar niet.

De overdrachtsmotor van Verkenner is eigen Rust-code onder MIT. Hij gebruikt de Linux-API `copy_file_range` op open bestandsdescriptors in begrensde stukken en hergebruikt één buffer per taak als terugval. Er is geen overdrachtscode uit GPL/LGPL-projecten overgenomen. Rond deze bewerkingen blijven de bestaande controles op bestandseigendom, naamconflicten, annulering en herstel bij fouten actief.

Instellingen staan in `~/.config/winp-gnome/settings.json` (standaardwaarden in [host/src/settings-defaults.json](host/src/settings-defaults.json)). Wie wil bijdragen, begint met [native/ARCH.md](native/ARCH.md), [native/APPS.md](native/APPS.md) en [tests/gnome/README.md](https://github.com/roboburr/WinPoint/blob/main/tests/gnome/README.md) (in het Engels) en draait voor een pull request `python3 -B tools/i18n/check.py` (elke tekst in de interface is een Nederlands/Engels paar) en `tests/rust-sandbox/run-tests.sh`.

## Bekende beperkingen

- De sneltoets Win+X werkt nog niet; open dat menu met een rechtsklik op Start.
- Instellingen voor specifieke hardware zijn afhankelijk van de aanwezige hardware en GNOME-diensten. Zie [Instellingen valideren](https://github.com/roboburr/WinPoint/blob/main/notes/history/VALIDATION_SETTINGS.md) voor het geteste bereik en de resterende grenzen.
- Het App-installatieprogramma is nog niet getest met echte installaties op een systeem.
- Wachtwoordvensters, berichten van PackageKit en NetworkManager en de onderdelen van GNOME zelf volgen de taal van het systeem, niet die van WinPoint.

## Licentie

WinPoint valt onder de [MIT-licentie](LICENSE); details staan in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), de volledige teksten in [LICENSES/](LICENSES/). Uitzonderingen:

- het **Win11-pictogramthema** van [yeyushengfan258](https://github.com/yeyushengfan258/Win11-icon-theme) (`vendor/icons/`, `vendor/icon-source/` en `vendor/ui/assets/icons/settings.svg`), dat onder **GPL-3.0-only** valt (wijzigingen in [vendor/ICON_PROVENANCE.md](vendor/ICON_PROVENANCE.md));
- de **Lotus-achtergronden**, met AI gemaakt en vrijgegeven onder [CC0-1.0](LICENSES/CC0-1.0.txt);
- de Rust-crates, die hun eigen licentie houden ([LICENSES/RUST-CRATES.md](LICENSES/RUST-CRATES.md)), en twee Rust-bestanden die uit CPython zijn vertaald (PSF-2.0).

De vermeldingen van derden en volledige licentieteksten staan ook op [winpoint.nl](https://winpoint.nl/third-party-licenses.html).

WinPoint is een onafhankelijk project, niet verbonden aan of goedgekeurd door Microsoft. Windows en Windows 11 zijn handelsmerken van Microsoft Corporation. Er zit geen code, materiaal of lettertype van Microsoft in. Alles volgt het uiterlijk en de zoektaal van Everything van voidtools; er zit geen code van voidtools in en het is niet verbonden aan voidtools.
