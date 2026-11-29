"""Private GTK regression: scaled labels, overlapping free positions and reachable overflow.

Run through the existing heavy/harness path with --session-mode winpoint,
--source worktree, the reviewed --build-dir and this --scenario. No live desktop.
The native tree omits invisible children: hidden tile allocations are never counted
as visible icons; each item must occur either in the grid or in the opened menu.
"""
import importlib.util
import json
from pathlib import Path

spec = importlib.util.spec_from_file_location('desktop_grid', Path(__file__).with_name('desktop-grid-edge.py'))
G = importlib.util.module_from_spec(spec)
spec.loader.exec_module(G)
MM = G.MM


def visible_icons(top):
    return {n['name'].removeprefix('desktop-item-'): n for n in MM.lib_tree(top)
            if n.get('name', '').startswith('desktop-item-')}


def menu_rows(top):
    return {n['name'].removeprefix('desktop-more-'): n for n in MM.lib_tree(top)
            if n.get('name', '').startswith('desktop-more-') and n['name'] != 'desktop-more-icons'}


def label_height(tile, css):
    return next(n['rect'][3] for n in MM.subtree(tile) if css in n.get('classes', []) and n.get('rect'))


def click_node(h, top, node):
    frame = MM.desktop_windows(h)['io.github.win11shell.Desktop']['frame']
    x, y, width, height = node['rect']
    MM.click_at(h, frame[0] + (x + width / 2) * frame[2] / top['width'],
                frame[1] + (y + height / 2) * frame[3] / top['height'])


def start_top(h):
    return next((t for t in h.native_state() if t.get('visible') and MM.node_named(t, 'start-window')), None)


def start_label(h):
    h.native({'native': 'click', 'name': 'tb-start'})
    top = h.until(lambda: start_top(h), 'private Start opens', 10)
    label = next(n for n in MM.lib_tree(top) if 'w11-tile-label' in n.get('classes', []))
    area = MM.node_named(top, 'start-pinned-area')
    h.require('Start Home has a scrollable viewport', bool(MM.node_named(top, 'start-home-scroll')))
    h.native({'native': 'click', 'name': 'tb-start'})
    h.until(lambda: not start_top(h), 'private Start closes', 10)
    return label['rect'][3], area['rect'][3]


def run(h):
    original = G.settings(h)
    old_text = h.gsettings_get('org.gnome.desktop.interface', 'text-scaling-factor')
    desktop = h.hm.RUN / 'home/Desktop'
    created = []
    try:
        h.eval(MM.KEYBOARD_PREPARE_JS)
        G.configure(h, 'large', 1.0)
        _, tile = G.trash(h)
        normal = label_height(tile, 'dt-item__label')
        start_normal, rows_normal = start_label(h)
        G.configure(h, 'large', 2.0)
        h.sleep(.5)
        _, tile = G.trash(h)
        enlarged = label_height(tile, 'dt-item__label')
        start_large, rows_large = start_label(h)
        h.require('desktop label really grows with 200 percent text, not only its grid cell',
                  enlarged >= normal * 1.7, normal=normal, enlarged=enlarged)
        h.require('Start caption and reserved pinned rows grow together',
                  start_large >= start_normal * 1.7 and rows_large > rows_normal,
                  labelHeights=[start_normal, start_large], pinnedHeights=[rows_normal, rows_large])

        # Two deliberately overlapping free positions are valid both now and after reload.
        m = G.configure(h, 'medium', 1.0, aligned=False)
        G.settings_set(h, 'desktop.positions', {'::thispc': {'x': 0, 'y': 0}, '::trash': {'x': 1, 'y': 0}})
        p = {'x': .4, 'y': 0}
        h.sleep(.7)
        G.drag(h, 'overlapping-free-placement', m, p)
        before = G.saved(h)
        G.settings_set(h, 'desktop.showIcons', False)
        h.until(lambda: not G.trash(h), 'icons hidden before refresh', 10)
        G.settings_set(h, 'desktop.showIcons', True)
        G.bounds(h, 'overlapping-after-refresh', m, p, edge=False)
        h.kill_panel()
        h.require('private panel restarts', h.restart_panel().get('panelMapped'))
        h.until(lambda: G.trash(h), 'free placement after restart', 15)
        G.bounds(h, 'overlapping-after-restart', m, p, edge=False)
        h.require('free overlapping coordinates are not silently rewritten', G.saved(h) == before,
                  before=before, after=G.saved(h))

        # Own, empty directories only; enough to exceed the large/200% grid in this private monitor.
        m = G.configure(h, 'large', 2.0)
        for i in range(m['cols'] * m['rows'] + 2):
            path = desktop / f'desktop-overflow-{i:03}'
            path.mkdir()
            created.append(path)
        positions = G.settings(h)['desktop']['positions']
        positions['::thispc'] = {'x': m['cols'] - 1, 'y': 0}
        positions['::trash'] = {'x': m['cols'] - 1, 'y': m['rows'] - 1}
        G.settings_set(h, 'desktop.positions', positions)
        h.until(lambda: MM.node_named(MM.desk_top(h), 'desktop-more-icons'), 'overflow button appears', 15)
        h.sleep(.8)  # Delayed initial placement must finish before the persistence snapshot.
        before = G.settings(h)['desktop']['positions']
        expected = {p.name for p in desktop.iterdir() if not p.name.startswith('.')} | {'::thispc', '::trash'}
        top = MM.desk_top(h)
        button = MM.node_named(top, 'desktop-more-icons')
        h.require('overflow button uses the top row, leaving the bottom-right corner available',
                  button['rect'][1] <= 4, button=button['rect'])
        click_node(h, top, next(iter(visible_icons(top).values())))
        MM.key(h, 'End')
        def focused_visible():
            current = visible_icons(MM.desk_top(h))
            focused = [key for key, node in current.items() if 'is-focused' in node.get('classes', [])]
            return focused if len(focused) == 1 else None
        focus = h.until(focused_visible, 'End selects a visible desktop item', 10)
        h.require('End does not move keyboard selection to a hidden overflow tile', bool(focus), focus=focus)
        MM.key(h, 'F2')
        rename = MM.node_named(MM.desk_top(h), 'desktop-rename')
        h.require('F2 never creates a rename entry outside the desktop', not rename or (
            0 <= rename['rect'][0] < m['width'] and 0 <= rename['rect'][1] < m['height']), rename=rename)
        MM.key(h, 'Escape')
        MM.key(h, 'Tab')
        MM.key(h, 'Return')
        h.until(lambda: menu_rows(MM.desk_top(h)), 'Tab and Enter open the overflow menu', 10)
        h.require('overflow is reachable by the real keyboard', bool(menu_rows(MM.desk_top(h))))
        MM.key(h, 'Escape')
        h.until(lambda: not menu_rows(MM.desk_top(h)), 'keyboard dismisses overflow', 10)
        top = MM.desk_top(h)
        click_node(h, top, MM.node_named(top, 'desktop-more-icons'))
        h.until(lambda: menu_rows(MM.desk_top(h)), 'scrollable overflow menu opens', 10)
        top = MM.desk_top(h)
        grid, rows = visible_icons(top), menu_rows(top)
        h.require('overflow rows stay readable at 200 percent text instead of wrapping one letter per line',
                  bool(rows) and all(row['rect'][2] >= 220 and row['rect'][3] <= 64 for row in rows.values()),
                  rowRects=[row['rect'] for row in rows.values()])
        h.require('every item is reachable exactly once, rather than counting hidden GTK allocations',
                  set(grid).isdisjoint(rows) and set(grid) | set(rows) == expected,
                  visible=sorted(grid), menu=sorted(rows), expected=sorted(expected))
        h.require('the reserved button footprint does not cover a visible grid tile',
                  all(not (r['rect'][0] < button['rect'][0] + button['rect'][2]
                           and r['rect'][0] + r['rect'][2] > button['rect'][0]
                           and r['rect'][1] < button['rect'][1] + button['rect'][3]
                           and r['rect'][1] + r['rect'][3] > button['rect'][1]) for r in grid.values()))
        h.screenshot('desktop-overflow-reachable-menu', surface='desktop', settle=.2)
        MM.key(h, 'Escape')
        G.settings_set(h, 'desktop.iconSize', 'small')
        h.until(lambda: not MM.node_named(MM.desk_top(h), 'desktop-more-icons'), 'more space restores grid icons', 10)
        top = MM.desk_top(h)
        h.require('all grid icons return when they fit', set(visible_icons(top)) == expected)
        h.require('overflow and restoration do not replace stored coordinates',
                  G.settings(h)['desktop']['positions'] == before)
        # Restore the full grid and activate the special item from the overflow list.
        G.settings_set(h, 'desktop.iconSize', 'large')
        h.until(lambda: MM.node_named(MM.desk_top(h), 'desktop-more-icons'), 'overflow returns', 10)
        h.native({'native': 'click', 'name': 'desktop-more-icons'})
        h.until(lambda: '::thispc' in menu_rows(MM.desk_top(h)), 'This PC reachable through menu', 10)
        h.native({'native': 'click', 'name': 'desktop-more-::thispc'})
        h.until(lambda: h.eval("global.display.list_all_windows().some(w=>w.get_wm_class()==='io.github.win11shell.Explorer')"),
                'overflow special item opens private Explorer', 15)
    finally:
        for path in reversed(created):
            path.rmdir()  # Only these owned, empty fixture directories.
        G.settings_set(h, 'desktop', original.get('desktop', {}))
        G.settings_set(h, 'taskbar.autoHide', original.get('taskbar', {}).get('autoHide', False))
        G.restore_text_scale(h, old_text)
