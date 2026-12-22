//! winp-explorer: the launcher of native File Explorer (the inode/directory handler, `--tab-ticket` and the desktop
//! entry); it execs `winp-gtk-explorer` from its own directory with its arguments (lib.rs exec_native_app).
fn main() {
    winp_host::run("explorer");
}
