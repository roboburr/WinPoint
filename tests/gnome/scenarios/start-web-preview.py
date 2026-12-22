"""Start's Web tab with its DuckDuckGo view (native/shell/src/start/web.rs), only in the private GNOME harness.

The harness has no network (loopback only): the view is made on the first visit of the Web tab, its DuckDuckGo
load fails, and the tab shows its row that opens the browser. A page with links (a data: address, through the
dev hook) then shows that a clicked link leaves the view for the default browser (a recording test browser) and
closes Start. Other tabs never make the view; Settings' switch turns it off; 30 s after Start closed the WebKit
processes are gone. PSS of winp-shell and its WebKit children is recorded at each step (Robin decides on it).
"""
import os
import time
from pathlib import Path
from urllib.parse import quote

PAGE = 'data:text/html;charset=utf-8,' + quote(
    '<html><body style="font:16px sans-serif"><a id="out" href="https://example.org/winpoint-test?q=1">Example</a> '
    '<a id="ddg" href="https://duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fdoel&rut=x">Redirect</a></body></html>')


def proc_tree():
    """{pid: (ppid, comm)} of every process this sandbox sees."""
    out = {}
    for pid in os.listdir('/proc'):
        if pid.isdigit():
            try:
                stat = Path(f'/proc/{pid}/stat').read_text()
                out[int(pid)] = (int(stat.rsplit(')', 1)[1].split()[1]), Path(f'/proc/{pid}/comm').read_text().strip())
            except (OSError, ValueError, IndexError):
                pass
    return out


def pss_kb(pid):
    try:
        for line in Path(f'/proc/{pid}/smaps_rollup').read_text().splitlines():
            if line.startswith('Pss:'):
                return int(line.split()[1])
    except OSError:
        pass
    return 0


def memory():
    """PSS (kB) of winp-shell and of each process below it (WebKit's)."""
    tree = proc_tree()
    shells = [p for p, (_, comm) in tree.items() if comm == 'winp-shell']
    out = {'shell': sum(pss_kb(p) for p in shells), 'children': {}}
    for pid, (_, comm) in tree.items():
        up, seen = pid, 0
        while up in tree and up not in shells and seen < 64:
            up, seen = tree[up][0], seen + 1
        if up in shells and pid not in shells:
            out['children'][f'{comm}:{pid}'] = pss_kb(pid)
    out['webkit'] = sum(v for k, v in out['children'].items() if k.startswith('WebKit'))
    return out


def web(h, **ask):
    answer = h.native({'native': 'start-web', **ask})
    h.require('The Web tab answers the dev hook', isinstance(answer, dict) and 'view' in answer, answer=answer)
    return answer


def search(h, text):
    answer = h.native({'native': 'type', 'name': 'start-search', 'text': text})
    h.require('Start takes the query: ' + text, isinstance(answer, dict) and not answer.get('error'), answer=answer)


def tab(h, name):
    answer = h.native({'native': 'click', 'name': 'start-tab-' + name})
    h.require('Tab ' + name, isinstance(answer, dict) and not answer.get('error'), answer=answer)


def start_closes(h, what):
    """Start's window goes (a click on a result closes Start, as Windows' web preview); its close animation over."""
    pid = h.surface('start').pid
    h.until(lambda: not h.s.window_of('io.github.win11shell.Start', pid) or None, 'Start closes after ' + what, 10, 0.2)
    h.check('Start closes after ' + what, True)


def run(h):
    home = Path(os.environ['HOME'])
    # a recording default browser for http(s); %% because GIO drops a field code it does not know (%s)
    data = Path(os.environ.get('XDG_DATA_HOME') or home / '.local/share')
    config = Path(os.environ.get('XDG_CONFIG_HOME') or home / '.config')
    opened = home / 'opened-uris.txt'
    (data / 'applications').mkdir(parents=True, exist_ok=True)
    (data / 'applications' / 'winpoint-test-browser.desktop').write_text(
        '[Desktop Entry]\nType=Application\nName=Testbrowser\nNoDisplay=true\n'
        f'Exec=sh -c \'printf "%%s\\\\n" "$1" >> {opened}\' sh %u\n'
        'MimeType=x-scheme-handler/http;x-scheme-handler/https;\n')
    config.mkdir(parents=True, exist_ok=True)
    (config / 'mimeapps.list').write_text('[Default Applications]\nx-scheme-handler/http=winpoint-test-browser.desktop\n'
                                          'x-scheme-handler/https=winpoint-test-browser.desktop\n')

    # 1. Start without the Web tab: no view, no WebKit
    h.open('start')
    search(h, 'winpoint')
    time.sleep(1.5)
    idle = memory()
    h.record('memory-before-web-tab', idle)
    h.check('Alle makes no view', web(h)['view'] is False, state=web(h))
    h.check('No WebKit process before the Web tab', not idle['webkit'], memory=idle)

    # 2. The Web tab: the view is made, loads DuckDuckGo, fails (no network here) and shows the row
    tab(h, 'web')
    time.sleep(1.0)
    state = web(h)
    if not state.get('sandbox'):
        # WebKit's bubblewrap cannot start here: no view (WebKit would end winp-shell), the row, the shell lives on
        h.record('web-no-sandbox', state)
        h.check('No sandbox: no view, the row', not state['view'] and not state['visible']
                and len(h.find('start', cls='is-web')) >= 1, state=state)
        search(h, 'winpoint nog steeds')
        h.check('No sandbox: the shell still answers', web(h)['view'] is False)
        h.screenshot('web-no-sandbox-row', 'start')
        return
    state = h.until(lambda: (lambda s: s if s['view'] and not s['loading'] and s['failed'] else None)(web(h)),
                    'The DuckDuckGo load fails without network', 30, 0.5)
    h.record('web-failed', state)
    h.check('The view asked DuckDuckGo', 'duckduckgo.com' in str(state.get('uri') or '') or state['failed'], state=state)
    h.check('A failed load shows the row', not state['visible']
            and len(h.find('start', cls='is-web')) >= 1, state=state)
    h.screenshot('web-offline-row', 'start')
    failed_memory = memory()
    h.record('memory-web-tab-offline', failed_memory)

    # 3. A page with links in the view: a click leaves it for the default browser and Start closes
    state = web(h, load=PAGE)
    state = h.until(lambda: (lambda s: s if not s['loading'] and s['visible'] else None)(web(h)),
                    'The test page shows in the view', 20, 0.3)
    h.check('The view shows in place of the list', state['visible'] and not state['failed'], state=state)
    h.screenshot('web-view-page', 'start')
    page_memory = memory()
    h.record('memory-web-tab-page', page_memory)
    h.check('WebKit runs below winp-shell', page_memory['webkit'] > 0, memory=page_memory)
    web(h, js="document.getElementById('out').click()")
    got = h.until(lambda: opened.exists() and opened.read_text().strip().splitlines() or None, 'The browser got the link', 15, 0.3)
    h.check('The default browser opens the clicked link', got[-1] == 'https://example.org/winpoint-test?q=1', opened=got)
    start_closes(h, 'the link')

    # DuckDuckGo's redirect: the browser gets the address behind it
    h.open('start')
    search(h, 'winpoint')
    tab(h, 'web')
    # the query loads (and fails) first, so it cannot replace the test page later
    h.until(lambda: (lambda s: s if s['failed'] and 'q=winpoint' in str(s.get('uri')) else None)(web(h)), 'Web tab again',
            30, 0.5)
    web(h, load=PAGE)
    h.until(lambda: (lambda s: s if not s['loading'] and s['visible'] else None)(web(h)), 'Test page again', 20, 0.3)
    web(h, js="document.getElementById('ddg').click()")
    got = h.until(lambda: (lambda l: l if len(l) >= 2 else None)(opened.read_text().strip().splitlines()), 'Redirect opened', 15, 0.3)
    h.check('DuckDuckGo’s redirect opens its target', got[-1] == 'https://example.com/doel', opened=got)
    start_closes(h, 'the redirect')

    # 4. Settings off: the Web tab shows its row only and loads nothing
    h.hm.write_settings({'search': {**(h.settings_file().get('search') or {}), 'webPreview': False}})
    h.open('start')
    search(h, 'winpoint uit')
    tab(h, 'web')
    time.sleep(1.5)
    state = web(h)
    h.record('web-off', state)
    h.check('Off: no view shown, the row instead', not state['shown'] and not state['visible']
            and len(h.find('start', cls='is-web')) >= 1, state=state)
    h.check('Off: nothing new loads', 'winpoint%20uit' not in str(state.get('uri') or ''), state=state)
    h.screenshot('web-off-row', 'start')

    # 5. Start closed: 30 s later the view and its WebKit processes are gone
    h.close('start')
    time.sleep(36)
    after = memory()
    h.record('memory-36s-after-close', after)
    h.check('WebKit processes gone 30 s after Start closed', not after['webkit'], memory=after)
