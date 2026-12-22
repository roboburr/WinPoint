"""The taskbar's menu over a toast (1.0.2, Robin's report: a VPN notification's text showed through the menu).

The toasts sit in the panel window with the flyouts; the compositor only blurs what lies behind that window. So:

1. A critical toast (it stays) at the bottom right, then a right click on empty taskbar space under it opens the
   taskbar's own menu (Task Manager, Taskbar settings) over the toast.
2. Where the menu's card covers the toast, the screen must look as it does with the same menu and no toast: the
   largest 8x8 block difference stays small (the toast's text showed through the 56 % tint before).
3. A click on the menu row over the toast reaches the menu (Settings opens), not the toast.
Dark theme with transparency on (the glass case); screenshots of both for a visual check.
"""
import importlib.util
import json
from pathlib import Path


def _load(name, file):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(file))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


T = _load('menu_toast_glass', 'glass-toasts.py')
MM = _load('menu_toast_mm', 'multi-monitor.py')

TITLE = 'VPN-test: verbonden met een server in Amsterdam'
BODY = 'Je verkeer is versleuteld en loopt nu via een beveiligde verbinding. Dit is een lange regel tekst.'
CRITICAL_JS = T.NOTIFY_JS.replace('new MT.Notification({source, title: TITLE, body: BODY})',
                                  'new MT.Notification({source, title: TITLE, body: BODY, urgency: MT.Urgency.CRITICAL})')
SETTINGS = 'io.github.win11shell.Settings'
SETTINGS_OPEN_JS = ("global.get_window_actors().map(a=>a.meta_window).some(w=>w.get_wm_class()==='" + SETTINGS
                    + "'&&!w.minimized)")
SETTINGS_CLOSE_JS = ("(()=>{for(const w of global.get_window_actors().map(a=>a.meta_window).filter(w=>w.get_wm_class()"
                     "==='" + SETTINGS + "'))w.delete(global.get_current_time());return true;})()")


def origin(h):
    bx, by, _, _ = h.eval(T.PANEL_BUFFER_JS)
    return bx, by


def on_screen(h, rect):
    bx, by = origin(h)
    return [bx + rect[0], by + rect[1], rect[2], rect[3]]


def toast_rect(h):
    cards = [n['rect'] for n in h.find('panel', cls='fo-toast') if n.get('rect')]
    return on_screen(h, cards[0]) if cards else None


def menu_open(h):
    rows = h.find('panel', name='menus-taskbar-settings')
    cards = [n for n in h.find('panel', cls='w11-mn') if n.get('rect')]
    return (rows, cards) if rows and cards else None


def close_menu(h):
    MM.key(h, 'Escape')
    MM.wait(h, lambda: not h.find('panel', name='menus-taskbar-settings'), 'taskbar menu closes', 5)


def open_menu(h, xs, y):
    """Right click at each x until the taskbar's own menu opens (a tray icon or the clock has menus of its own)."""
    for x in xs:
        MM.click_at(h, x, y, button=3)
        if MM.wait(h, lambda: menu_open(h), f'taskbar menu at x={x}', 2.5, 0.15):
            return x
        MM.key(h, 'Escape')
        h.sleep(0.4)
    return None


def block_diff(h, first, second, area, size=8):
    """The largest mean |difference| of an 8x8 block (0-255) and the overall mean, inside `area` (screen px)."""
    Pixbuf = h.s.GdkPixbuf.Pixbuf
    a = Pixbuf.new_from_file(str(h.hm.RUN / 'shots' / first))
    b = Pixbuf.new_from_file(str(h.hm.RUN / 'shots' / second))
    da, db = a.get_pixels(), b.get_pixels()
    sa, sb, ca, cb = a.get_rowstride(), b.get_rowstride(), a.get_n_channels(), b.get_n_channels()
    x0, y0, w, hgt = area
    worst, total, count = 0.0, 0, 0
    for by in range(y0, y0 + hgt - size + 1, size):
        for bx in range(x0, x0 + w - size + 1, size):
            block = 0
            for y in range(by, by + size):
                for x in range(bx, bx + size):
                    ia, ib = y * sa + x * ca, y * sb + x * cb
                    block += sum(abs(da[ia + c] - db[ib + c]) for c in range(3))
            total += block
            count += size * size * 3
            worst = max(worst, block / (size * size * 3))
    return round(worst, 2), round(total / count, 2) if count else None


def run(h):
    T.change(h, 'theme.mode', 'dark')
    T.change(h, 'theme.transparency', True)
    T.change(h, 'accessibility.highContrast', False)
    h.eval(MM.KEYBOARD_PREPARE_JS)
    width, height = h.hm.WIDTH, h.hm.HEIGHT
    y = height - MM.BAR // 2

    h.eval(CRITICAL_JS.replace('TITLE', json.dumps(TITLE)).replace('BODY', json.dumps(BODY)))
    toast = h.until(lambda: toast_rect(h), 'critical toast appears', 10)
    h.sleep(0.8)  # its slide-in
    toast = toast_rect(h)
    h.record('toast', toast)

    xs = list(range(int(toast[0]) + 24, int(toast[0] + toast[2]) - 60, 36))
    x = open_menu(h, xs, y)
    h.require('the taskbar menu opens from empty taskbar space under the toast', x is not None, tried=xs)
    h.sleep(0.6)
    rows, cards = menu_open(h)
    card = on_screen(h, cards[0]['rect'])
    h.record('menu-card', card)
    left, top = max(card[0], toast[0]) + 4, max(card[1], toast[1]) + 4
    right = min(card[0] + card[2], toast[0] + toast[2]) - 4
    bottom = min(card[1] + card[3], toast[1] + toast[3]) - 4
    overlap = [int(left), int(top), int(right - left), int(bottom - top)]
    h.require('the menu card covers part of the toast', overlap[2] > 40 and overlap[3] > 24, overlap=overlap)
    shot_area = (max(0, int(min(card[0], toast[0])) - 16), max(0, int(min(card[1], toast[1])) - 16))
    shot_area = (*shot_area, min(width, int(max(card[0] + card[2], toast[0] + toast[2])) + 16) - shot_area[0],
                 min(height, int(max(card[1] + card[3], toast[1] + toast[3])) + 16) - shot_area[1])
    with_toast = h.screenshot('menu-over-toast-dark', area=None, settle=0.3)
    h.screenshot('menu-over-toast-dark-crop', area=shot_area, settle=0)

    # The row over the toast takes the click (the menu lies above the toast), and the toast stays.
    row = on_screen(h, rows[0]['rect'])
    point = (row[0] + row[2] / 2, row[1] + row[3] / 2)
    over = toast[0] <= point[0] <= toast[0] + toast[2] and toast[1] <= point[1] <= toast[1] + toast[3]
    h.record('settings-row', {'rect': row, 'overToast': over})
    if over:
        MM.click_at(h, *point)
        opened = MM.wait(h, lambda: h.eval(SETTINGS_OPEN_JS), 'Settings opens from the menu row over the toast', 12)
        h.check('a click on the menu row over the toast reaches the menu (Settings opens)', bool(opened))
        h.check('the toast is still there after that click', toast_rect(h) is not None)
        h.eval(SETTINGS_CLOSE_JS)
        MM.wait(h, lambda: not h.eval(SETTINGS_OPEN_JS), 'Settings closes', 10)
        h.sleep(0.8)
    else:
        close_menu(h)

    # The same menu without a toast: the reference. A critical toast stays until its close button is clicked.
    for _ in range(3):
        buttons = [n for n in h.find('panel', cls='fo-toast-close') if n.get('rect')]
        if not buttons:
            break
        r = on_screen(h, buttons[0]['rect'])
        MM.click_at(h, r[0] + r[2] / 2, r[1] + r[3] / 2)
        MM.wait(h, lambda: toast_rect(h) is None, 'the toast closes', 4, 0.2)
    T.wait_no_toasts(h, timeout=10)
    h.require('the toast is gone for the reference shot', toast_rect(h) is None)
    h.require('the same menu opens again at the same x', open_menu(h, [x], y) == x)
    h.sleep(0.6)
    again = on_screen(h, menu_open(h)[1][0]['rect'])
    h.require('the reference menu card is where it was', all(abs(a - b) <= 1 for a, b in zip(again, card)),
              first=card, again=again)
    without_toast = h.screenshot('menu-without-toast-dark', area=None, settle=0.3)
    h.screenshot('menu-without-toast-dark-crop', area=shot_area, settle=0)
    worst, mean = block_diff(h, with_toast, without_toast, overlap)
    h.record('menu-over-toast-difference', {'worstBlock': worst, 'mean': mean, 'area': overlap})
    h.check('no toast text shows through the menu card (8x8 blocks differ by at most 12 of 255)', worst <= 12,
            worstBlock=worst, mean=mean)
    close_menu(h)

    failed = [c['check'] for c in h.results['checks'] if not c['ok']]
    h.require('All menu-over-toast checks passed', not failed, failed=failed)
