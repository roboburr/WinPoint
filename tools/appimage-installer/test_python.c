/* Compile separately under Xvfb. Every command is intercepted before it can
 * reach a real package manager, privilege prompt or WinPoint installer. */
#define _GNU_SOURCE
#include <gtk/gtk.h>
#include <gdk/wayland/gdkwayland.h>
#include <unistd.h>
#include <errno.h>
#include <string.h>

static gboolean missing = TRUE, is_arch, installed, root_user, wayland = TRUE, pk_available = TRUE;
static const char *version = "26.04", *simulated_plan = "Inst python3 (3.14 main [amd64])\n";
static int code, operations, queries, module_status;
static int fake_access(const char *path, int mode) {
    (void)mode;
    if ((!strcmp(path, "/usr/bin/python3") && missing) ||
        (!strcmp(path, "/usr/bin/pkexec") && !pk_available)) {
        errno = ENOENT;
        return -1;
    }
    return 0;
}
static const char *fake_env(const char *name) {
    if (!strcmp(name, "XDG_CURRENT_DESKTOP")) return "ubuntu:GNOME";
    if (!strcmp(name, "XDG_SESSION_TYPE")) return "wayland";
    if (!strcmp(name, "WAYLAND_DISPLAY")) return "wayland-0";
    if (!strcmp(name, "HYPRLAND_INSTANCE_SIGNATURE")) return is_arch ? "test" : NULL;
    return NULL;
}
static char *fake_os(const char *key) {
    return g_strdup(!strcmp(key, "ID") ? (is_arch ? "arch" : "ubuntu") : version);
}
static GSubprocess *fake_command(GSubprocessLauncher *launcher, const char *const *args, GError **error) {
    g_autofree char *cmd = g_strjoinv(" ", (char **)args);
    const char *plan = simulated_plan;
    if (!strcmp(args[0], "/usr/bin/pkexec")) {
        operations++;
        g_assert_cmpstr(cmd, ==, (is_arch
            ? "/usr/bin/pkexec --disable-internal-agent /usr/bin/pacman -S --needed --ignore hyprland --noconfirm python"
            : "/usr/bin/pkexec --disable-internal-agent /usr/bin/apt-get --yes --no-install-recommends --no-upgrade --no-remove install python3"));
        if (!code && installed) { missing = FALSE; module_status = 0; }
        g_autofree char *result = g_strdup_printf("%d", code);
        return g_subprocess_launcher_spawn(launcher, error, "/bin/sh", "-c",
            "echo 'test lock https://example:dummy@invalid.test/' >&2; exit \"$1\"", "fixture", result, NULL);
    }
    queries++;
    if (!strcmp(cmd, "/usr/bin/pacman -Qq")) plan = "glibc\nhyprland\n";
    else g_assert_cmpstr(cmd, ==, (is_arch
        ? "/usr/bin/pacman -S --needed --ignore hyprland --noconfirm --print --print-format %n python"
        : "/usr/bin/apt-get --simulate --yes --no-install-recommends --no-upgrade --no-remove install python3"));
    return g_subprocess_launcher_spawn(launcher, error, "/usr/bin/printf", "%s", plan, NULL);
}
static GSubprocess *fake_modules(const char *const *args, GSubprocessFlags flags, GError **error) {
    g_assert_cmpstr(args[0], ==, "/usr/bin/python3");
    g_assert_cmpstr(args[1], ==, "-I");
    g_assert_cmpstr(args[2], ==, "-B");
    g_assert_cmpstr(args[3], ==, "-c");
    g_assert_nonnull(strstr(args[4], "import http.client, ssl, tarfile, urllib.request"));
    g_assert_nonnull(strstr(args[4], "sys.version_info >= (3, 11)"));
    g_autofree char *status = g_strdup_printf("%d", module_status);
    return g_subprocess_new(flags, error, "/bin/sh", "-c", "exit \"$1\"", "fixture", status, NULL);
}
#define g_subprocess_newv fake_modules
static int fake_exec(const char *exe, char *const args[]) {
    const char *answer = is_arch ? "WINPOINT_PROBE_OK hyprland\n" : "WINPOINT_PROBE_OK ubuntu\n";
    if (strcmp(exe, "/usr/bin/python3") || strcmp(args[4], "probe")) _exit(77);
    ssize_t n = write(STDOUT_FILENO, answer, strlen(answer));
    _exit(n > 0 ? 0 : 1);
}
#define main wizard_main
#define access fake_access
#define g_get_os_info fake_os
#define g_getenv fake_env
#define getuid() (root_user ? 0 : 1000)
#define geteuid() (root_user ? 0 : 1000)
#define g_subprocess_launcher_spawnv fake_command
#define execv fake_exec
#undef GDK_IS_WAYLAND_DISPLAY
#define GDK_IS_WAYLAND_DISPLAY(d) (wayland)
#include "setup.c"
#undef main

static void wait_result(Page expected) {
    gint64 deadline = g_get_monotonic_time() + 4000000;
    while ((page == PROBING || page == ADDING_PYTHON) && g_get_monotonic_time() < deadline) {
        g_main_context_iteration(NULL, FALSE);
        g_usleep(1000);
    }
    if (page != expected) g_printerr("page %d, expected %d, message %s\n", page, expected, gtk_label_get_text(GTK_LABEL(message)));
    g_assert_cmpint(page, ==, expected);
}
static void click_install(Page result) {
    g_signal_emit_by_name(primary, "clicked");
    g_assert_cmpint(page, ==, ADDING_PYTHON);
    g_assert_true(prevent_close(window, NULL));
    g_assert_false(gtk_widget_get_visible(auth));
    g_assert_false(gtk_widget_get_visible(cancel_button));
    g_assert_false(gtk_widget_get_sensitive(primary));
    g_assert_false(gtk_widget_get_sensitive(language));
    g_assert_true(escape(NULL, GDK_KEY_Escape, 0, 0, NULL));
    wait_result(result);
}
int main(void) {
    g_assert_true(native_host());
    g_assert_false(native_machine("armv7l"));
    g_assert_false(native_machine("riscv64"));
#ifdef __aarch64__
    g_assert_true(native_machine("aarch64"));
    g_assert_true(native_machine("arm64"));
    g_assert_false(native_machine("x86_64"));
#else
    g_assert_true(native_machine("x86_64"));
    g_assert_false(native_machine("arm64"));
    g_assert_false(native_machine("aarch64"));
#endif
    g_assert_true(safe_plan(UBUNTU, "Inst python3 (3.14 main [arm64])", NULL, NULL));
    g_assert_true(safe_plan(UBUNTU, "Inst libpython (3.14 main [amd64])\nInst python3 (3.14 main [amd64])", NULL, NULL));
    g_assert_false(safe_plan(UBUNTU, "Inst python3 [3.13] (3.14 main [amd64])", NULL, NULL));
    g_assert_false(safe_plan(UBUNTU, "Inst python3 (3.14 main [amd64])\nRemv foo", NULL, NULL));
    g_assert_false(safe_plan(UBUNTU, "Inst python3 (3.14)\nPurg bar", NULL, NULL));
    g_assert_false(safe_plan(UBUNTU, "Inst foo (1.0)", NULL, NULL));
    g_assert_false(safe_plan(HYPRLAND, "python\n", "", NULL));
    g_assert_false(safe_plan(HYPRLAND, "python\nhyprland", "other", NULL));
    g_assert_false(safe_plan(HYPRLAND, "glibc\npython\n", "glibc\n", NULL));
    g_assert_false(safe_plan(HYPRLAND, "python\n", "python\n", NULL));
    g_assert_true(safe_plan(HYPRLAND, "python\n", "python-libs\n", NULL));
    g_assert_false(safe_plan(UBUNTU, "Inst python3 (3.14)\nConf pending (1.0)", NULL, NULL));
    g_assert_true(safe_plan(UBUNTU, "Inst python3 (3.14)\nConf python3 (3.14)", NULL, NULL));
    char *args[] = {"setup", "--self-test", NULL};
    g_assert_cmpint(wizard_main(2, args), ==, 0);
    gtk_init();
    GtkApplication *app = gtk_application_new("nl.winpoint.InstallerTest", G_APPLICATION_NON_UNIQUE);
    g_assert_true(g_application_register(G_APPLICATION(app), NULL, NULL));
    line = g_string_new(NULL);
    icon = "/nonexistent/winpoint.png";
    session_launcher = "/nonexistent/session";
    backend = "inert-probe";
    activate(app, NULL);
    wait_result(NEED_PYTHON);
    g_assert_cmpstr(gtk_button_get_label(GTK_BUTTON(primary)), ==, "Install Python");
    gtk_drop_down_set_selected(GTK_DROP_DOWN(language), 0);
    wait_result(NEED_PYTHON);
    g_assert_cmpstr(gtk_button_get_label(GTK_BUTTON(primary)), ==, "Python installeren");
    root_user = TRUE;
    g_signal_emit_by_name(primary, "clicked");
    wait_result(DENIED);
    root_user = FALSE;
    wayland = FALSE;
    run_backend(TRUE); wait_result(DENIED);
    wayland = TRUE;
    version = "24.04";
    run_backend(TRUE); wait_result(DENIED);
    version = "26.10";
    pk_available = FALSE;
    run_backend(TRUE); wait_result(DENIED);
    pk_available = TRUE;
    run_backend(TRUE); wait_result(NEED_PYTHON);
    g_assert_cmpint(queries, ==, 0);
    g_assert_cmpint(operations, ==, 0);
    simulated_plan = "Inst python3 (3.14 main [amd64])\nInst libc6 [2.4] (3.1 main [amd64])";
    click_install(NEED_PYTHON);
    g_assert_cmpint(operations, ==, 0);
    g_assert_nonnull(strstr(gtk_label_get_text(GTK_LABEL(message)), "libc6"));
    simulated_plan = "Inst python3 (3.14 main [amd64])";
    click_install(DENIED); /* A changed plan requires a fresh review. */
    g_assert_cmpint(operations, ==, 0);
    for (int i = 0; i < 4; i++) {
        code = (int[]){126, 127, 100, 0}[i];
        g_signal_emit_by_name(primary, "clicked");
        wait_result(NEED_PYTHON);
        click_install(DENIED);
        g_assert_cmpint(operations, ==, i+1);
        if (!i) g_assert_nonnull(strstr(reason,"geannuleerd"));
        if (i == 2) {
            GtkTextIter start, end;
            gtk_text_buffer_get_bounds(log_buffer, &start, &end);
            g_autofree char *text = gtk_text_buffer_get_text(log_buffer, &start, &end, FALSE);
            g_assert_nonnull(strstr(text, "test lock"));
            g_assert_null(strstr(text, "dummy"));
        }
    }
    installed = TRUE;
    run_backend(TRUE); wait_result(NEED_PYTHON);
    click_install(READY);
    g_assert_cmpint(platform, ==, UBUNTU);
    run_backend(TRUE); wait_result(READY);
    g_assert_cmpint(operations, ==, 5);
    missing = is_arch = TRUE;
    simulated_plan = "glibc\npython\n";
    run_backend(TRUE); wait_result(NEED_PYTHON);
    click_install(DENIED);
    g_assert_cmpint(operations, ==, 5);
    simulated_plan = "python\n";
    run_backend(TRUE); wait_result(NEED_PYTHON);
    click_install(READY);
    g_assert_cmpint(platform, ==, HYPRLAND);
    g_assert_cmpint(operations, ==, 6);
    is_arch = FALSE;
    module_status = 1; /* A broken executable must not trigger package operations. */
    run_backend(TRUE); wait_result(DENIED);
    module_status = 41; /* Interpreter present, Python standard library missing. */
    simulated_plan = "python3 is already the newest version.";
    run_backend(TRUE); wait_result(NEED_PYTHON);
    click_install(DENIED);
    g_assert_cmpint(operations, ==, 6);
    simulated_plan = "Inst python3 (3.14 main [amd64])";
    installed = FALSE;
    run_backend(TRUE); wait_result(NEED_PYTHON);
    click_install(DENIED); /* A zero exit code alone is not sufficient. */
    g_assert_cmpint(operations, ==, 7);
    installed = TRUE;
    simulated_plan = "Inst python3 (3.14 main [amd64])\nInst libc6:amd64 [2.4] (3.1 main [amd64])";
    run_backend(TRUE); wait_result(NEED_PYTHON);
    click_install(NEED_PYTHON);
    g_assert_cmpint(operations, ==, 7);
    g_assert_nonnull(strstr(gtk_label_get_text(GTK_LABEL(message)), "libc6:amd64"));
    click_install(READY);
    g_assert_cmpint(operations, ==, 8);
    missing = TRUE;
    run_backend(TRUE); wait_result(NEED_PYTHON);
    g_assert_false(prevent_close(window, NULL));
    g_signal_emit_by_name(cancel_button, "clicked");
    g_assert_cmpint(operations, ==, 8);
    g_print("OK: 12 plan cases, unsupported platforms, permission, retry, cancellation, Dutch/English, Ubuntu and Arch success, full and minimal Python, broken executable, unchanged existing Python flow\n");
    return 0;
}
