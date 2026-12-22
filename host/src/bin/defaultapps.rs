//! winp-default-apps: the launcher of native Default apps; it execs `winp-gtk-defaultapps` from its own directory
//! (lib.rs exec_native_app), which starts `winp-app --app defaultapps --http-only` as its backend.
fn main() {
    winp_host::run("defaultapps");
}
