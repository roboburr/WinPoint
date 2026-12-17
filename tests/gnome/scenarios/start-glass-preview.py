"""Check Start glass, opaque fallbacks and search in the private Wayland session."""

BRIDGE = "Main.extensionManager.lookup('win11-gnome@win11shell.local').stateObj._panelBridge._frostedBridge"


def change(h, path, value):
    reply = h.backend('settings', 'settings.set', {'path': path, 'value': value})
    h.require(f'Setting applied: {path}={value}', not (isinstance(reply, dict) and reply.get('error')), reply=reply)


def run(h):
    h.open('settings:home')
    for name, mode, transparency, high_contrast in (
        ('dark', 'dark', True, False),
        ('light', 'light', True, False),
        ('opaque', 'dark', False, False),
        ('high-contrast', 'dark', True, True),
    ):
        change(h, 'theme.mode', mode)
        change(h, 'theme.transparency', transparency)
        change(h, 'accessibility.highContrast', high_contrast)
        h.click('panel', 'tb-start', real=False)
        h.until(lambda: bool(h.find('start', 'start-search')), f'Start opens in {name}', 8)
        h.sleep(0.5)
        entries = h.eval(f'{BRIDGE}.status()')['entries']
        glass = [entry for entry in entries if entry['kind'] == 'start' and entry['effect']]
        expected = transparency and not high_contrast
        h.check(f'Expected compositor glass in {name}', bool(glass) == expected, entries=glass)
        h.check(f'Expected GTK glass class in {name}', bool(h.find('start', cls='w11-glass')) == expected)
        if expected:
            effect = all(entry['refraction'] for entry in glass)
            h.check(f'Start edge refraction exists in {name}', effect)
        h.screenshot(f'start-glass-{name}', surface='start', settle=.2)
        if name == 'dark':
            h.native({'native': 'type', 'name': 'start-search', 'text': 'instellingen'})
            h.until(lambda: bool(h.find('start', cls='w11-sr-row')), 'Start search displays results', 8)
        h.click('panel', 'tb-start', real=False)
        h.until(lambda: not h.find('start', 'start-search'), f'Start closes in {name}', 8)
    failed = [check['check'] for check in h.results['checks'] if not check['ok']]
    h.require('Every glass option passed', not failed, failed=failed)
