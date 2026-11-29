"""Independent COPY-only GTK4 file-drop receiver for the private GNOME harness.

It records metadata from Gdk.FileList; it never reads, copies, moves or deletes source files.
The caller supplies a report in its own private run directory.
"""
import argparse
import json
import os
from pathlib import Path
import tempfile

import gi
gi.require_version('Gtk', '4.0')
from gi.repository import Gdk, Gio, Gtk


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--report', type=Path, required=True)
    args = parser.parse_args()
    report = args.report
    if not report.is_absolute() or not report.parent.is_dir() or os.path.lexists(report):
        raise SystemExit('A new absolute report path in an existing private directory is required')
    os.umask(0o077)
    state = {'version': 1, 'pid': os.getpid(), 'ready': False, 'enters': 0, 'leaves': 0, 'drops': []}

    def save():
        fd, temporary = tempfile.mkstemp(prefix='.desktop-drop-', dir=report.parent)
        try:
            with os.fdopen(fd, 'w') as stream:
                json.dump(state, stream, ensure_ascii=False, indent=2)
                stream.write('\n')
                stream.flush()
                os.fsync(stream.fileno())
            os.replace(temporary, report)
        finally:
            Path(temporary).unlink(missing_ok=True)

    def describe(drop):
        return {'actions': int(drop.get_actions()),
                'mimeTypes': sorted(drop.get_formats().get_mime_types()),
                'hasFileList': drop.get_formats().contain_gtype(Gdk.FileList.__gtype__)}

    app = Gtk.Application(application_id='org.example.WinPointDesktopDrop', flags=Gio.ApplicationFlags.NON_UNIQUE)

    def activate(application):
        window = Gtk.ApplicationWindow(application=application, title='Desktop file drop receiver')
        window.set_default_size(480, 320)
        label = Gtk.Label(label='Drop the two private test files here\nCOPY only — source files stay untouched')
        label.set_margin_top(30)
        label.set_margin_bottom(30)
        label.set_margin_start(20)
        label.set_margin_end(20)
        target = Gtk.DropTarget.new(Gdk.FileList, Gdk.DragAction.COPY)

        def enter(controller, _x, _y):
            drop = controller.get_current_drop()
            state['enters'] += 1
            state['lastEnter'] = describe(drop)
            save()
            return Gdk.DragAction.COPY if drop.get_actions() & Gdk.DragAction.COPY else Gdk.DragAction(0)

        def leave(_controller):
            state['leaves'] += 1
            save()

        def receive(controller, value, _x, _y):
            drop = controller.get_current_drop()
            details = describe(drop)
            files = value.get_files()
            paths, uris = [f.get_path() for f in files], [f.get_uri() for f in files]
            # get_actions is unique at drop-start unless ASK was offered. This target offers only COPY.
            accepted = details['actions'] == int(Gdk.DragAction.COPY) and bool(files) and all(
                path is not None and Path(path).is_absolute() for path in paths)
            details.update(paths=paths, uris=uris, receivedType=value.__gtype__.name,
                           targetActions=int(controller.get_actions()), accepted=accepted,
                           negotiatedAction='copy' if accepted else 'rejected')
            state['drops'].append(details)
            save()
            label.set_label(f'Received {len(files)} files via Gdk.FileList (COPY)' if accepted else 'Drop rejected')
            return accepted

        target.connect('enter', enter)
        target.connect('leave', leave)
        target.connect('drop', receive)
        label.add_controller(target)
        window.set_child(label)
        window.present()
        state['ready'] = True
        save()

    app.connect('activate', activate)
    app.run([])


if __name__ == '__main__':
    main()
