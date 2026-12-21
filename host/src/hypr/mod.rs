//! Native Hyprland compositor support: IPC utilities and the D-Bus bridge (`win11-panel --hypr-bridge`)
//! implementing `io.github.win11shell.GnomeBridge` for Hyprland / Omarchy sessions.
pub(crate) mod bridge;
pub(crate) mod dispatch;
pub(crate) mod ipc;

pub(crate) use bridge::run;

