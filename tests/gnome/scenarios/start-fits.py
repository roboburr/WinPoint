"""Start shows its whole home view without scrolling, in every layout (start.layout), with every row of pins and of
recommendations filled: the home content is no taller than the area that shows it (start-home-scroll).

Robin, 17-12: with "More pins" (4 rows of pins and, then, 2 of recommendations) Start scrolled by 32 px.
"""

import json
import time

LAYOUTS = (('morePins', 4, 1), ('default', 3, 3), ('moreRecommendations', 2, 4))
FILES = 10


def change(h, path, value):
    """Rewrite the private settings.json as the host does; the shell follows the file."""
    data = json.loads((h.hm.RUN / 'config/win11-gnome/settings.json').read_text() or '{}')
    group, key = path.split('.')
    section = dict(data.get(group) or {})
    section[key] = value
    h.hm.write_settings({group: section})
    h.record(f'settings {path}', value)
    h.sleep(0.8)


def recent_files(h):
    """FILES documents in the private home and the history that names them, so every row of recommendations fills."""
    docs = h.hm.RUN / 'home' / 'Documenten'
    docs.mkdir(parents=True, exist_ok=True)
    now = time.time()
    entries = []
    for i in range(FILES):
        path = docs / f'Verslag {i + 1}.txt'
        path.write_text(f'Verslag {i + 1}\n')
        stamp = time.strftime('%Y-%m-%dT%H:%M:%S', time.gmtime(now - 60 * (i + 1))) + 'Z'
        entries.append(
            f'  <bookmark href="{path.as_uri()}" added="{stamp}" modified="{stamp}" visited="{stamp}">\n'
            '    <info>\n'
            '      <metadata owner="http://freedesktop.org">\n'
            '        <mime:mime-type type="text/plain"/>\n'
            '        <bookmark:applications>\n'
            f'          <bookmark:application name="Teksteditor" exec="&apos;gnome-text-editor %u&apos;" '
            f'modified="{stamp}" count="1"/>\n'
            '        </bookmark:applications>\n'
            '      </metadata>\n'
            '    </info>\n'
            '  </bookmark>\n')
    xbel = h.hm.RUN / 'data' / 'recently-used.xbel'
    xbel.parent.mkdir(parents=True, exist_ok=True)
    xbel.write_text('<?xml version="1.0" encoding="UTF-8"?>\n<xbel version="1.0"\n'
                    '      xmlns:bookmark="http://www.freedesktop.org/standards/desktop-bookmarks"\n'
                    '      xmlns:mime="http://www.freedesktop.org/standards/shared-mime-info"\n>\n'
                    + ''.join(entries) + '</xbel>\n')


def home_recs(h):
    """The recommendations of the home view (not those of the hidden "Meer" page)."""
    home = h.find('start', cls='w11-start-home')
    return [n for n in h.hm.tree_nodes([{'tree': home[0]}]) if 'w11-rec' in (n.get('classes') or [])] if home else []


def rect(h, *, name=None, cls=None):
    found = [n['rect'] for n in h.find('start', name, cls=cls) if n.get('rect')]
    return found[0] if found else None


def run(h):
    recent_files(h)
    change(h, 'start.showRecommended', True)
    for layout, pins, recs in LAYOUTS:
        change(h, 'start.layout', layout)
        h.click('panel', 'tb-start', real=False)
        h.until(lambda: bool(h.find('start', 'start-search')), f'Start opens with {layout}', 8)
        try:
            h.until(lambda: len(home_recs(h)) >= recs * 2 or None,
                    f'{recs * 2} recommendations with {layout}', 6, 0.2)
        except TimeoutError:
            pass
        h.sleep(0.4)
        shown = len(home_recs(h))
        h.check(f'{layout}: {recs} row(s) of recommendations filled', shown == recs * 2, shown=shown)
        clip = rect(h, name='start-home-scroll')
        home = rect(h, cls='w11-start-home')
        h.check(f'{layout}: the home view fits without scrolling', bool(clip and home) and home[3] <= clip[3] + 0.5,
                clip=clip, home=home, over=(home[3] - clip[3]) if clip and home else None)
        h.screenshot(f'start-{layout}', surface='start', settle=0.2)
        h.click('panel', 'tb-start', real=False)
        h.until(lambda: not h.find('start', 'start-search'), f'Start closes with {layout}', 8)
    failed = [check['check'] for check in h.results['checks'] if not check['ok']]
    h.require('Every layout fits', not failed, failed=failed)
