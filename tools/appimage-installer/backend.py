"""PTY backend for WinPoint Setup. The subprocess owns the terminal, including authentication."""
import importlib.util
import errno
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import urllib.error


def load_bootstrap():
    # Isolated Python (-I) excludes the script directory. Load the bundled sibling only.
    path = Path(__file__).resolve().with_name("bootstrap.py")
    spec = importlib.util.spec_from_file_location("winpoint_bootstrap", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


bootstrap = load_bootstrap()
tr = bootstrap.tr


def load_upgrade_pause():
    # The source launcher embeds this shared module next to the backend. A
    # direct developer run can load the same helper from the source checkout.
    path = Path(__file__).resolve().with_name("upgrade_pause.py")
    if not path.is_file():
        path = Path(__file__).resolve().parents[2] / "scripts" / "upgrade_pause.py"
    spec = importlib.util.spec_from_file_location("winpoint_upgrade_pause", path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


upgrade_pause = load_upgrade_pause()


def stage(name):
    print("WINPOINT_STAGE", name, flush=True)


def error(reason, status=1):
    print("WINPOINT_ERROR", " ".join(reason.split()), flush=True)
    return status


def explain(reason):
    # Keep the same authoritative checks as the terminal bootstrap, and give
    # each refusal a useful next action in the graphical installer.
    messages = (
        ("Open de terminal in een Wayland-sessie.", "Open the terminal in a Wayland session.",
         "Start WinPoint Setup in een Wayland-sessie. Meld je af en kies Wayland bij de volgende aanmelding.",
         "Start WinPoint Setup in a Wayland session. Sign out and choose Wayland when signing in again."),
        ("Open een terminal als gewone gebruiker en voer de opdracht uit zonder sudo.",
         "Run the command in a terminal as a regular user without sudo.",
         "Start WinPoint Setup als gewone gebruiker, zonder sudo.",
         "Start WinPoint Setup as a regular user, without sudo."),
        ("WinPoint vereist Linux op x86-64 of ARM64.", "WinPoint requires Linux on x86-64 or ARM64.",
         "Gebruik een 64-bits Linux-systeem op ARM64 of x86-64.",
         "Use 64-bit Linux on ARM64 or x86-64."),
        ("Werk de systeemversie van Python 3 bij.", "Update your system Python 3.",
         "Python 3 is te oud. Werk je systeem bij en open WinPoint Setup opnieuw.",
         "Python 3 is too old. Update your system and open WinPoint Setup again."),
        ("Gebruik Ubuntu 26.04 of 26.10 met GNOME op Wayland.",
         "Use Ubuntu 26.04 or 26.10 with GNOME on Wayland.",
         "Deze Ubuntu-sessie wordt niet ondersteund. Gebruik Ubuntu 26.04 of 26.10 met GNOME op Wayland.",
         "This Ubuntu session is unsupported. Use Ubuntu 26.04 or 26.10 with GNOME on Wayland."),
        ("De SHA-256-controle is mislukt.", "SHA-256 verification failed.",
         "Het gedownloade bestand komt niet overeen met de officiële download. Klik op Opnieuw proberen om het opnieuw te downloaden.",
         "The downloaded file does not match the official download. Select Try again to download a new copy."),
        ("Onvolledige download.", "Incomplete download.",
         "De download is onvolledig. Controleer je internetverbinding en probeer het opnieuw.",
         "The download is incomplete. Check your internet connection and try again."),
        ("De controlesom wijkt af van GitHub.", "The published checksum disagrees with GitHub.",
         "De officiële bestanden komen niet overeen. Probeer het later opnieuw.",
         "The official download files do not match. Please try again later."),
        ("Geen geldige stabiele WinPoint-versie gevonden.", "No valid stable WinPoint release found.",
         "Er is momenteel geen geldige WinPoint-download beschikbaar. Probeer het later opnieuw.",
         "A valid WinPoint download is currently unavailable. Please try again later."),
        ("Onverwachte omleiding van GitHub.", "Unexpected GitHub redirect.",
         "De officiële downloadlocatie is niet beschikbaar. Probeer het later opnieuw.",
         "The official download location is unavailable. Please try again later."),
        ("Onverwachte downloadgrootte of HTTP-status.", "Unexpected download size or HTTP status.",
         "De server gaf een onverwachte download terug. Probeer het later opnieuw.",
         "The server returned an unexpected download. Please try again later."),
        ("Download te groot.", "Download too large.",
         "Het gedownloade bestand is groter dan verwacht. Probeer het later opnieuw.",
         "The downloaded file is larger than expected. Please try again later."),
        ("Onveilig of te groot archief.", "Unsafe or oversized archive.",
         "Het installatiepakket bevat onverwachte bestanden. Klik op Opnieuw proberen om het opnieuw te downloaden.",
         "The installation package contains unexpected files. Select Try again to download a new copy."),
        ("Ongeldige hoofdmap.", "Invalid release directory.",
         "Het installatiepakket is onjuist ingedeeld. Probeer het later opnieuw.",
         "The installation package has an unexpected layout. Please try again later."),
        ("Het installatieprogramma ontbreekt of is niet uitvoerbaar.", "The installer is missing or not executable.",
         "Het installatiepakket is onvolledig. Klik op Opnieuw proberen om het opnieuw te downloaden.",
         "The installation package is incomplete. Select Try again to download a new copy."),
    )
    for nl_source, en_source, nl_message, en_message in messages:
        if reason == tr(nl_source, en_source):
            return tr(nl_message, en_message)
    if reason.startswith("WinPoint v"):
        return reason
    return reason + " " + tr("Bekijk de details en probeer het opnieuw.", "Review the details and try again.")


def check_migration(approved, lang):
    migration = upgrade_pause.inspect()
    if migration.state == "blocked":
        raise upgrade_pause.PauseError(upgrade_pause.blocked_message(migration, lang))
    if migration.state == "pause" and not approved:
        raise upgrade_pause.PauseError(tr("WinPoint is nog actief. Controleer het systeem opnieuw en kies WinPoint tijdelijk pauzeren.",
                                         "WinPoint is still running. Check the system again and choose to pause WinPoint temporarily."))


def install(lang, approved=False):
    signal.signal(signal.SIGINT, signal.default_int_handler)
    stage("checking")
    options = bootstrap.environment()
    check_migration(approved, lang)
    top, archive = bootstrap.release()
    print("WINPOINT_RELEASE", top.removeprefix("winpoint-"), archive[1], flush=True)
    stage("downloading")
    with tempfile.TemporaryDirectory(prefix=".winpoint-", dir=Path.home()) as folder:
        package = Path(folder) / "download.tar.gz"
        with package.open("xb") as stream:
            bootstrap.download(*archive, output=stream)
        stage("extracting")
        root = Path(folder) / top
        installer = bootstrap.unpack(package, root)
        env = bootstrap.installer_env()
        env["WINPOINT_SETUP_GUI"] = "1"
        # The GUI signals this supervisor only. Never signal the package manager
        # or interrupt install.py once its transaction has begun.
        cancel = Path(folder) / "cancel"
        env["WINPOINT_SETUP_CANCEL_FILE"] = str(cancel)

        def request_cancel(*_):
            try:
                cancel.touch(mode=0o600, exist_ok=False)
            except FileExistsError:
                pass
            except OSError:
                # A failed request must not abort the wait or tear down a running install.
                message = tr("Annuleren is mislukt. Wacht tot de installatie klaar is.",
                             "Cancellation failed. Wait for setup to finish.")
                os.write(2, f"WINPOINT_NOTICE {message}\n".encode())

        signal.signal(signal.SIGINT, request_cancel)
        signal.signal(signal.SIGTERM, request_cancel)
        # install.sh sends building and installing as the two phases begin.
        # No pipes or copied input. pkexec/sudo interact directly through the inherited session.
        with upgrade_pause.paused(approved, lang) as pause:
            env["WINPOINT_LEGACY_PAUSE_SUPERVISED"] = "1"
            status = subprocess.run([installer, *options, "--lang", lang], cwd=root, env=env).returncode
            print(flush=True)  # Ensure pause notices and the next marker start on their own line after a prompt.
            if status == 0:
                pause.commit()
        if status == 130 and cancel.is_file():
            raise KeyboardInterrupt
    if status:
        code = status if status > 0 else 128 - status
        return error(tr(f"De installatie is gestopt met foutcode {code}. Bekijk Details om het probleem op te lossen en probeer het opnieuw.",
                        f"Installation stopped with error code {code}. Review Details to resolve the problem and try again."), code)
    stage("completed")
    return 0


def main(args):
    approved = len(args) == 4 and args[0] == "install" and args[-1] == "--pause-winpoint"
    if approved:
        args = args[:-1]
    if len(args) != 3 or args[1] != "--lang" or args[2] not in ("nl", "en") or args[0] not in ("probe", "install"):
        return error(tr("De installer kon niet goed starten. Open WinPoint Setup opnieuw.", "Setup could not start correctly. Open WinPoint Setup again."), 2)
    command, _, lang = args
    bootstrap.NL = lang == "nl"
    try:
        if command == "probe":
            options = bootstrap.environment()
            migration = upgrade_pause.inspect()
            if migration.state == "pause":
                print("WINPOINT_MIGRATION pause", flush=True)
            elif migration.state == "blocked":
                mode = "blocked" if migration.reason == "apps" else "session"
                print("WINPOINT_MIGRATION", mode, ", ".join(upgrade_pause.program_labels(migration.programs, lang)), flush=True)
            if migration.programs:
                print("WINPOINT_MIGRATION_DETAILS", ", ".join(migration.programs), flush=True)
            print("WINPOINT_PROBE_OK", "hyprland" if "--hyprland" in options else "ubuntu", flush=True)
            return 0
        return install(lang, approved)
    except KeyboardInterrupt:
        return error(tr("Installatie geannuleerd. Je kunt later opnieuw proberen.", "Installation cancelled. You can try again later."), 130)
    except urllib.error.HTTPError as exc:
        return error(tr(f"Download via GitHub mislukt (HTTP {exc.code}). Probeer het later opnieuw.",
                        f"GitHub download failed (HTTP {exc.code}). Please try again later."))
    except (urllib.error.URLError, ConnectionError, TimeoutError, bootstrap.http.client.HTTPException):
        return error(tr("Download mislukt. Controleer je internetverbinding en probeer het opnieuw.",
                        "Download failed. Check your internet connection and try again."))
    except (bootstrap.json.JSONDecodeError, UnicodeError):
        return error(tr("WinPoint kon geen geldige downloadgegevens ophalen. Probeer het later opnieuw.", "WinPoint could not obtain valid download information. Please try again later."))
    except ValueError as exc:
        return error(explain(str(exc)))
    except upgrade_pause.PauseError as exc:
        return error(str(exc))
    except (bootstrap.tarfile.TarError, EOFError):
        return error(tr("Het installatiepakket is beschadigd of kan niet worden uitgepakt. Klik op Opnieuw proberen.", "The installation package is damaged or could not be unpacked. Select Try again."))
    except OSError as exc:
        if exc.errno == errno.ENOSPC:
            return error(tr("Er is onvoldoende vrije schijfruimte. Maak ruimte vrij en probeer het opnieuw.", "There is not enough free disk space. Free some space and try again."))
        if exc.errno in (errno.EACCES, errno.EPERM, errno.EROFS):
            return error(tr("WinPoint kan niet naar de installatiemap schrijven. Controleer de toegangsrechten en probeer het opnieuw.", "WinPoint cannot write to the installation folder. Check its permissions and try again."))
        return error(tr(f"Systeemfout {exc.errno}. Controleer de vrije ruimte en toegangsrechten.",
                        f"System error {exc.errno}. Check free space and permissions."))
    except Exception:
        # Untrusted HTTP and archive exceptions may contain credentials, URLs or terminal controls.
        return error(tr("De installatie kon niet worden voltooid. Probeer het opnieuw. Blijft het probleem bestaan, sluit de wizard en download WinPoint Setup opnieuw.", "Could not complete the installation. Try again. If the problem persists, close setup and download WinPoint Setup again."))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
