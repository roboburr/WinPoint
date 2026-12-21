"""Keep Explorer's blur attached during a real, sustained GNOME window move."""
import json

BRIDGE = "Main.extensionManager.lookup('win11-gnome@win11shell.local').stateObj._panelBridge._frostedBridge"
EXPLORER = "io.github.win11shell.Explorer"


def state(h):
    return h.eval(f"""(() => {{
        const glass = {BRIDGE};
        const window = global.get_window_actors().map(a => a.meta_window)
            .find(w => w.get_wm_class() === {json.dumps(EXPLORER)});
        if (!window) return null;
        const entry = glass._entries.get(window);
        return {{blur: Boolean(entry?.effect), moving: glass.isMoving(window)}};
    }})()""")


def run(h):
    h.open("explorer")
    h.until(lambda: (state(h) or {}).get("blur"), "Explorer glass", 12)
    result = h.eval(f"""(async () => {{
        const Clutter = (await import('gi://Clutter')).default;
        const GLib = (await import('gi://GLib')).default;
        const wait = ms => new Promise(resolve => GLib.timeout_add(
            GLib.PRIORITY_DEFAULT, ms, () => {{ resolve(); return GLib.SOURCE_REMOVE; }}));
        const glass = {BRIDGE};
        const window = global.get_window_actors().map(a => a.meta_window)
            .find(w => w.get_wm_class() === {json.dumps(EXPLORER)});
        const pointer = global.stage.get_context().get_backend().get_default_seat()
            .create_virtual_device(Clutter.InputDeviceType.POINTER_DEVICE);
        const first = window.get_frame_rect();
        const original = glass._entries.get(window);
        const x = first.x + first.width - 200, y = first.y + 14;
        const us = () => GLib.get_monotonic_time();
        const steps = [];
        pointer.notify_absolute_motion(us(), x, y);
        await wait(100);
        pointer.notify_button(us(), Clutter.BUTTON_PRIMARY, Clutter.ButtonState.PRESSED);
        try {{
            for (let i = 1; i <= 8; i++) {{
                pointer.notify_absolute_motion(us(), x + 7*i, y + 5*i);
                await wait(100);
                const entry = glass._entries.get(window);
                steps.push({{moving: glass.isMoving(window), blur: Boolean(entry?.effect),
                    sameEntry: entry === original}});
            }}
        }} finally {{
            pointer.notify_button(us(), Clutter.BUTTON_PRIMARY, Clutter.ButtonState.RELEASED);
        }}
        await wait(500);
        const last = window.get_frame_rect();
        return {{steps, dx: last.x-first.x, dy: last.y-first.y,
            released: !glass.isMoving(window), blur: Boolean(glass._entries.get(window)?.effect)}};
    }})()""")
    h.record("explorer.move", result)
    h.require("Explorer moves while the primary pointer button is held",
              result["dx"] >= 20 and result["dy"] >= 15, result=result)
    h.require("Explorer keeps the same blur throughout the move",
              len(result["steps"]) == 8 and
              all(s["blur"] and s["sameEntry"] for s in result["steps"]), result=result)
    # Mutter starts the grab after its drag threshold. The first sampled motion
    # can occur before the grab signal, while the button is already pressed.
    h.require("The active move grab persists after crossing the drag threshold",
              all(s["moving"] for s in result["steps"][1:]), result=result)
    h.require("Ending the grab keeps the focused window blurred",
              result["released"] and result["blur"], result=result)
    h.screenshot("explorer-after-move")
    h.open("settings")
    h.until(lambda: not (state(h) or {}).get("blur"), "Explorer fade after focus leaves", 8)
    h.require("Explorer blur is released on focus loss", not state(h)["blur"])
    h.open("explorer")
    h.until(lambda: (state(h) or {}).get("blur"), "Explorer refocus", 8)
    h.require("Explorer blur returns on refocus", state(h)["blur"])
