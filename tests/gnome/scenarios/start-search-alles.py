"""Start's search with Alles's index (native/shell/src/start/alles.rs), only in the private GNOME harness.

Before Alles ever ran there is no saved index: the Bestanden tab says so. Then Alles builds its index (the only
index worker; it installs the index in the private cache), closes, and Start's Alle and Bestanden tabs search that
saved index read-only through the panel's backend (host services/index/snapshot.rs): the newest file first,
".mp4" as an extension, ".bashrc" as a dot name (and no hidden files otherwise), Alles's error for a query it does
not understand. Apps keeps to installed apps and Instellingen to WinPoint Settings, whose result opens its page.
"""
import os
import time
from pathlib import Path

DAY = 86400
NOW = time.time()
# (path, age in days): the newest first in Start
FILES = [
    ('Documenten/verslag-oud.odt', 2000), ('Documenten/Verslag jaar 2026.pdf', 200), ('Afbeeldingen/verslag-foto.png', 900),
    ('Documenten/factuur-2023.pdf', 1300), ('Downloads/handleiding.pdf', 20),
    ('Video/clip-oud.mp4', 1500), ('Video/clip-nieuw.mp4', 40), ('Video/clip.mp4.txt', 1),
    ('.cache/thumbs/preview.mp4', 1), ('.bashrc', 300), ('.config/winpoint-test.conf', 10),
]


def start_text(h):
    """Labels of the visible Start window: section heads, result titles, empty block, kinds of rows."""
    tops = h.state('start')       # one snapshot: every list below is from the same moment
    out = {}
    for cls in ('w11-sr-head', 'w11-sr-title', 'w11-sr-empty-title', 'w11-sr-empty-hint', 'w11-detail-name'):
        out[cls] = [n.get('label') for n in h.find('start', cls=cls, state=tops) if n.get('label')]
    out['loading'] = len(h.find('start', cls='w11-sr-loading', state=tops))
    for kind in ('file', 'setting', 'app', 'web', 'alles'):
        out[kind] = len(h.find('start', cls='is-' + kind, state=tops))
    out['rows'] = len(h.find('start', cls='w11-sr-row', state=tops))
    return out


def search(h, text):
    answer = h.native({'native': 'type', 'name': 'start-search', 'text': text})
    h.require('Start takes the query: ' + text, isinstance(answer, dict) and not answer.get('error'), answer=answer)
    time.sleep(0.35)              # past Start's 110 ms pause before it searches: no answer for the last query


def tab(h, name):
    answer = h.native({'native': 'click', 'name': 'start-tab-' + name})
    h.require('Tab ' + name, isinstance(answer, dict) and not answer.get('error'), answer=answer)


def settled(h, label, ok, timeout=15):
    """Wait until Start has stopped loading and `ok(text)` holds; the last text either way."""
    last = {}

    def probe():
        last['t'] = start_text(h)
        return last['t'] if not last['t']['loading'] and ok(last['t']) else None
    try:
        return h.until(probe, label, timeout, 0.2)
    except TimeoutError:
        h.record('Timeout: ' + label, last.get('t'))
        raise


def files_of(t):
    """The file titles on the Bestanden tab, in order (its last row is Alles's)."""
    return t['w11-sr-title'][:t['file']]


def run(h):
    home = Path(os.environ['HOME'])
    for rel, age in FILES:
        p = home / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(b'winpoint')
        os.utime(p, (NOW - age * DAY, NOW - age * DAY))

    # 1. Alles never ran: no saved index
    h.open('start')
    search(h, 'verslag')
    tab(h, 'files')
    t = settled(h, 'No index yet: Bestanden says so', lambda t: t['w11-sr-empty-title'])
    h.record('no-index', t)
    h.check('No index: Alles has not indexed yet', any('nog niet geïndexeerd' in s for s in t['w11-sr-empty-title']),
            titles=t['w11-sr-empty-title'])
    h.check('No index: no web row on Bestanden, Alles’s row follows', not t['web'] and t['alles'] == 1, text=t)
    h.screenshot('files-no-index', 'start')
    h.close('start')

    # 2. Alles builds its index (and installs it in the private cache), then closes. Its automatic roots are the
    # disks (in the sandbox "/", an empty directory): the private home through the host's test seam instead.
    h.open('alles', env={'WIN11SHELL_INDEX_ROOTS': str(home)})

    def indexed():
        found = h.backend('alles', 'index.search', {'query': 'verslag', 'limit': 10}) or {}
        return found if found.get('total') == 3 else None
    h.until(indexed, 'Alles indexed the files', 180, 1)
    h.close('alles')

    # 3. Bestanden: the index Alles saved, the newest first
    h.open('start')
    search(h, 'verslag')
    tab(h, 'files')
    t = settled(h, 'Bestanden: index results', lambda t: t['file'] >= 3)
    h.record('files-verslag', t)
    h.check('Bestanden: the newest verslag first', files_of(t) == ['Verslag jaar 2026.pdf', 'verslag-foto.png', 'verslag-oud.odt'],
            files=files_of(t))
    h.check('Bestanden: last row is Alles’s', t['w11-sr-title'][-1] == 'Meer resultaten in Alles', titles=t['w11-sr-title'])
    h.screenshot('files-newest-first', 'start')

    # Alle: "pdf" puts the most recent pdf on top of its files
    tab(h, 'all')
    search(h, 'pdf')
    t = settled(h, 'Alle: pdf files', lambda t: t['file'] >= 3)
    h.record('all-pdf', t)
    order = [x for x in t['w11-sr-title'] if x.endswith('.pdf')]
    h.check('Alle: the newest pdf first', order[:3] == ['handleiding.pdf', 'Verslag jaar 2026.pdf', 'factuur-2023.pdf'], pdfs=order)
    h.screenshot('all-pdf-newest-first', 'start')

    # Bestanden: ".mp4" is an extension (not clip.mp4.txt, not what the hidden .cache holds)
    tab(h, 'files')
    search(h, '.mp4')
    t = settled(h, '.mp4: the mp4 files', lambda t: t['file'] >= 2)
    h.record('files-mp4', t)
    h.check('.mp4: the two clips, newest first', files_of(t) == ['clip-nieuw.mp4', 'clip-oud.mp4'], files=files_of(t))
    h.screenshot('files-dot-mp4', 'start')
    # ".bashrc" is a dot name; without the dot the hidden file stays hidden, as in Windows
    search(h, '.bashrc')
    t = settled(h, '.bashrc: the dot name', lambda t: t['file'] >= 1)
    h.check('.bashrc: found', files_of(t)[:1] == ['.bashrc'], files=files_of(t))
    search(h, '.config')
    t = settled(h, '.config: the dot folder', lambda t: t['file'] >= 1)
    h.check('.config: the dot folder', '.config' in files_of(t), files=files_of(t))
    h.screenshot('files-dot-name', 'start')
    search(h, 'bashrc')
    t = settled(h, 'bashrc: nothing hidden', lambda t: t['w11-sr-empty-title'])
    h.check('bashrc without dot: no hidden file', t['file'] == 0
            and t['w11-sr-empty-title'] == ['Geen bestanden voor “bashrc”'], text=t)

    # Alles's language, and its error for a query it does not understand
    search(h, 'ext:pdf')
    t = settled(h, 'ext:pdf', lambda t: t['file'] >= 3)
    h.check('ext:pdf: the three pdfs, newest first', files_of(t) == ['handleiding.pdf', 'Verslag jaar 2026.pdf', 'factuur-2023.pdf'],
            files=files_of(t))
    search(h, 'size:abc')
    t = settled(h, 'size:abc is Alles’s error', lambda t: t['w11-sr-empty-title'])
    h.record('bad-query', t)
    h.check('Bad query title', t['w11-sr-empty-title'] == ['Alles begrijpt deze zoekopdracht niet'], titles=t['w11-sr-empty-title'])
    h.check('Bad query: Alles’s message', any('size:>10mb' in s for s in t['w11-sr-empty-hint']), hints=t['w11-sr-empty-hint'])
    h.screenshot('files-bad-query', 'start')

    # 4. Apps keeps to installed apps, Instellingen to WinPoint Settings
    search(h, 'verslag')
    tab(h, 'apps')
    t = settled(h, 'Apps: no files', lambda t: True)
    h.check('Apps: no files, no settings', t['file'] == 0 and t['setting'] == 0, text=t)
    tab(h, 'settings')
    search(h, 'donkere modus')
    t = settled(h, 'Instellingen: settings only', lambda t: t['setting'] >= 1)
    h.record('settings-dark', t)
    h.check('Instellingen: only settings', t['rows'] >= 1 and not (t['file'] or t['alles'] or t['web'] or t['app']), text=t)
    h.check('Instellingen: Kleuren first', t['w11-sr-title'][:1] == ['Kleuren'], titles=t['w11-sr-title'])
    h.screenshot('settings-dark-mode', 'start')
    search(h, 'zzgeeninstelling')
    t = settled(h, 'Instellingen: nothing', lambda t: t['w11-sr-empty-title'])
    h.check('Instellingen: its own empty text, no web row', t['rows'] == 0
            and t['w11-sr-empty-title'] == ['Geen instellingen voor “zzgeeninstelling”'], text=t)
    # its result opens Settings on the page
    search(h, 'donkere modus')
    settled(h, 'Instellingen: Kleuren again', lambda t: t['w11-sr-title'][:1] == ['Kleuren'])
    h.native({'native': 'click', 'name': 'start-detail-action-0'})

    def kleuren():
        titles = [str(w.get('title', '')) for w in h.window_titles() or [] if isinstance(w, dict)]
        return titles if any('Kleuren' in x for x in titles) else None
    titles = h.until(kleuren, 'Settings opens on Kleuren', 15, 0.5)
    h.record('settings-window', titles)
    h.check('Settings opened on Kleuren', any('Kleuren' in x for x in titles), titles=titles)

    # 5. English
    h.set_language('en')
    h.open('start')
    search(h, '.mp4')
    tab(h, 'files')
    t = settled(h, 'English: mp4 files', lambda t: t['file'] >= 2)
    h.record('files-mp4-en', t)
    h.check('English: Files head and last row', t['w11-sr-head'] == ['Files'] and t['w11-sr-title'][-1] == 'More results in Alles',
            text=t)
    search(h, 'zzgeenbestand')
    t = settled(h, 'English: no files', lambda t: t['w11-sr-empty-title'])
    h.check('English: no files text', t['w11-sr-empty-title'] == ['No files for “zzgeenbestand”'], titles=t['w11-sr-empty-title'])
    h.screenshot('files-empty-en', 'start')
    h.close('start')
