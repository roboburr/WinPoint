//! winp-installer: the launcher of the native App Installer (reviewed installation of downloaded Linux application
//! packages); it execs `winp-gtk-installer` from its own directory with its arguments (lib.rs exec_native_app).
fn main() {
    winp_host::run("installer");
}
