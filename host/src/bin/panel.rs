//! winp-panel: the launcher of the native GTK 4 shell (it execs `winp-shell` from its own directory, D-G70) and,
//! with `--http-only`, that shell's backend: the host's services over the JSON API (lib.rs run_http_only).
fn main() {
    // For people only: tools read the version from the file (lib.rs VERSION_LINE), never by running a binary,
    // because `run` execs winp-shell first, which starts or activates the shell (D-G74a).
    let arg1 = std::env::args().nth(1);
    if arg1.as_deref() == Some("--version") {
        print!("{}", winp_host::VERSION_LINE);
        return;
    }
    if arg1.as_deref() == Some("--hypr-bridge") {
        std::process::exit(winp_host::run_hypr_bridge());
    }
    // The panel's backend is the single writer of the own desktop entries' names (contracts C6).
    winp_host::enable_desktop_entries();
    winp_host::run("panel");
}
