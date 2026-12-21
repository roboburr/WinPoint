# Sourced by the native packaging scripts. Never accept a target override.
arch=$(uname -m)
case "$arch" in
    x86_64)
        machine=3e00
        tool_digest=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
        ;;
    aarch64)
        machine=b700
        tool_digest=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
        ;;
    *) echo "Unsupported build architecture $arch" >&2; exit 1 ;;
esac
image="WinPoint-Installer-$arch.AppImage"
runtime="runtime-$arch"
check_native() {
    test "$(od -An -N7 -tx1 -- "$1" | tr -d ' \n')" = 7f454c46020101
    test "$(od -An -j18 -N2 -tx1 -- "$1" | tr -d ' \n')" = "$machine"
}
