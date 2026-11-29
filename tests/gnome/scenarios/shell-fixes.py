"""One guarded private session for the desktop and taskbar regressions fixed after 0.9.11."""
import importlib.util
from pathlib import Path


def run(h):
    for filename in ('desktop-placement.py', 'taskbar-autohide.py', 'desktop-app-drop.py'):
        spec = importlib.util.spec_from_file_location(filename.replace('-', '_').replace('.', '_'), Path(__file__).with_name(filename))
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        module.run(h)
