"""Private compositor regression: real bottom-edge input, keyboard flyouts and secondary GTK popovers.

Use the guarded harness, --session-mode winpoint and --second-monitor 1280x960.
All settings, virtual input and compositor queries belong to that private session.
"""
import importlib.util
from pathlib import Path

spec = importlib.util.spec_from_file_location('autohide_grid', Path(__file__).with_name('desktop-grid-edge.py'))
G = importlib.util.module_from_spec(spec)
spec.loader.exec_module(G)
MM = G.MM
STATE = """(()=>{const b=Main.extensionManager.lookup('win11-gnome@win11shell.local')?.stateObj?._panelBridge;
if(!b)return null;return {enabled:b._autoHide,present:b._panelPresent,hidden:b._panelInhibited,
strut:!!b._strut,start:b._startOpen(),exclusive:b._panelExclusive,
holds:[...b._popoverHolds.values()].reduce((n,s)=>n+s.size,0),
strips:[...b._strips.values()].map(e=>({monitor:e.monitor,hidden:e.inhibited,strut:!!e.strut}))};})()"""


def state(h):
    return h.eval(STATE)


def run(h):
    original = G.settings(h).get('taskbar', {})
    monitors = h.monitors()
    main = next(m for m in monitors if m['primary'])
    other = next((m for m in monitors if not m['primary']), None)
    center = ['move', main['x'] + main['w'] // 2, main['y'] + main['h'] // 2]
    try:
        MM.pointer(h, [center])
        G.settings_set(h, 'taskbar', {**original, 'autoHide': True, 'allDisplays': True})
        h.until(lambda: (s := state(h)) and s['enabled'] and s['present'] and s['hidden'], 'taskbar hides', 10)
        h.sleep(.7)
        s = state(h)
        h.require('auto-hide removes primary and secondary struts',
                  not s['strut'] and all(not e['strut'] and e['hidden'] for e in s['strips']), state=s)
        before = h.work_area(main['index'])
        h.require('auto-hide releases the full primary screen height', before['h'] == main['h'], area=before, monitor=main)
        MM.pointer(h, [['move', main['x'] + main['w'] // 2, main['y'] + main['h'] - 20], ['wait', 250]])
        h.require('moving over the invisible strip above the edge does not reveal it', state(h)['hidden'])
        MM.pointer(h, [['move', main['x'] + main['w'] // 2, main['y'] + main['h'] - 1]])
        h.until(lambda: not state(h)['hidden'], 'bottom edge reveals primary', 5)
        h.require('revealing the taskbar does not move maximised windows', h.work_area(main['index']) == before)
        h.screenshot('autohide-primary-revealed', area=(main['x'], main['y'] + main['h'] - 100, main['w'], 100))
        MM.pointer(h, [center])
        h.until(lambda: state(h)['hidden'], 'taskbar hides again after leaving', 5)
        h.native({'native': 'flyout', 'name': 'quick'})
        h.until(lambda: (s := state(h)) and s['exclusive'] and not s['hidden'], 'keyboard flyout maps hidden panel before focus', 10)
        h.sleep(.7)
        h.require('open keyboard flyout stays visible away from bottom edge', not state(h)['hidden'])
        h.native({'native': 'flyout', 'name': 'quick'})
        h.until(lambda: state(h)['hidden'], 'closing flyout restores auto-hide', 5)
        h.native({'native': 'click', 'name': 'tb-start'})
        h.until(lambda: (s := state(h)) and s['start'] and not s['hidden'], 'Start reveals and retains taskbar', 10)
        h.native({'native': 'click', 'name': 'tb-start'})
        h.until(lambda: (s := state(h)) and not s['start'] and s['hidden'], 'closing Start restores auto-hide', 10)

        if other:
            def strip_hidden():
                return next(e['hidden'] for e in state(h)['strips'] if e['monitor'] == other['index'])
            h.until(lambda: any(e['monitor'] == other['index'] for e in state(h)['strips']), 'secondary taskbar adopted', 10)
            x, bottom = other['x'] + other['w'] - 35, other['y'] + other['h']
            MM.pointer(h, [['move', x, bottom - 1]])
            h.until(lambda: not strip_hidden(), 'secondary bottom edge reveals only its strip', 5)
            h.require('secondary reveal leaves main taskbar hidden', state(h)['hidden'])
            MM.click_at(h, x, bottom - 24, 3)
            h.until(lambda: state(h)['holds'] > 0, 'secondary GTK menu announces auto-hide hold', 10)
            MM.pointer(h, [['move', x, bottom - 170], ['wait', 900]])
            h.require('GTK menu above secondary taskbar stays open after leaving the strip', not strip_hidden(), state=state(h))
            MM.key(h, 'Escape')
            MM.pointer(h, [center])
            h.until(lambda: state(h)['holds'] == 0 and strip_hidden(), 'closing secondary menu releases auto-hide hold', 10)
        G.settings_set(h, 'taskbar.autoHide', False)
        h.until(lambda: (s := state(h)) and not s['enabled'] and not s['hidden'] and s['strut'], 'turning auto-hide off restores taskbar and strut', 10)
        h.until(lambda: h.work_area(main['index'])['h'] == main['h'] - 48, 'normal taskbar reserves exactly one strip', 10)
    finally:
        G.settings_set(h, 'taskbar', original)
