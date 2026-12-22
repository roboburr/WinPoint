/* Native preflight for missing Python or standard-library modules. The Python backend
 * still owns the full system probe and the separate WinPoint installation. */
#include <gdk/wayland/gdkwayland.h>
#include <sys/utsname.h>

#define PKEXEC "/usr/bin/pkexec", "--disable-internal-agent"
#define APT "/usr/bin/apt-get"
#define APT_ARGS "--yes", "--no-install-recommends", "--no-upgrade", "--no-remove", "install", "python3"
#define PACMAN "/usr/bin/pacman"
#define PACMAN_ARGS "-S", "--needed", "--ignore", "hyprland", "--noconfirm"

typedef enum { PYTHON_OK, PYTHON_INCOMPLETE, PYTHON_ERROR } PythonState;

static PythonState python_state(void) {
    if (access(PYTHON, X_OK)) return errno == ENOENT ? PYTHON_INCOMPLETE : PYTHON_ERROR;
    /* python3-minimal can have an interpreter but no HTTP, TLS or archive modules.
     * The original backend owns the version check, including old interpreters. */
    const char *args[] = {PYTHON, "-I", "-B", "-c",
        "import sys\n"
        "if sys.version_info >= (3, 11):\n"
        " try: import http.client, ssl, tarfile, urllib.request\n"
        " except ImportError: sys.exit(41)\n", NULL};
    g_autoptr(GSubprocess) proc = g_subprocess_newv(args,
        G_SUBPROCESS_FLAGS_STDOUT_SILENCE | G_SUBPROCESS_FLAGS_STDERR_SILENCE, NULL);
    if (!proc || !g_subprocess_wait(proc, NULL, NULL) || !g_subprocess_get_if_exited(proc))
        return PYTHON_ERROR;
    int status = g_subprocess_get_exit_status(proc);
    return status == 0 ? PYTHON_OK : status == 41 ? PYTHON_INCOMPLETE : PYTHON_ERROR;
}

/* The wizard must match the host even when Python is not installed yet. */
static gboolean native_machine(const char *machine) {
#if defined(__aarch64__) && defined(__LP64__) && defined(__AARCH64EL__)
    return !strcmp(machine, "aarch64") || !strcmp(machine, "arm64");
#elif defined(__x86_64__) && defined(__LP64__)
    return !strcmp(machine, "x86_64");
#else
#error WinPoint Setup requires a native 64-bit ARM or x86 build
#endif
}

static gboolean native_host(void) {
    struct utsname host;
    return !uname(&host) && !strcmp(host.sysname, "Linux") && native_machine(host.machine);
}

static System python_system(void) {
    if (!native_host()) return UNKNOWN;
    g_autofree char *id = g_get_os_info(G_OS_INFO_KEY_ID);
    const char *sig = g_getenv("HYPRLAND_INSTANCE_SIGNATURE");
    if (g_strcmp0(id, "ubuntu") == 0) {
        g_autofree char *version = g_get_os_info(G_OS_INFO_KEY_VERSION_ID);
        const char *desktop = g_getenv("XDG_CURRENT_DESKTOP");
        if ((g_strcmp0(version, "26.04") != 0 && g_strcmp0(version, "26.10") != 0) ||
            (sig && *sig) || !desktop || access("/usr/bin/gnome-shell", X_OK)) return UNKNOWN;
        g_auto(GStrv) names = g_strsplit(desktop, ":", -1);
        for (char **s = names; *s; ++s) {
            if (!g_ascii_strcasecmp(*s, "ubuntu") || !g_ascii_strcasecmp(*s, "gnome") ||
                !g_ascii_strcasecmp(*s, "winpoint")) return UBUNTU;
        }
    } else if (id && !access("/etc/arch-release", F_OK) && sig && *sig &&
               !access("/usr/bin/hyprctl", X_OK) &&
               (!access("/usr/bin/Hyprland", X_OK) || !access("/usr/bin/hyprland", X_OK))) {
        return HYPRLAND;
    }
    return UNKNOWN;
}

static const char *python_preflight(void) {
    if (!getuid() || !geteuid())
        return T("Start WinPoint Setup als gewone gebruiker, zonder sudo.",
                 "Start WinPoint Setup as a regular user, without sudo.");
    const char *session = g_getenv("XDG_SESSION_TYPE"), *display = g_getenv("WAYLAND_DISPLAY");
    if (!display || !*display || (session && *session && g_ascii_strcasecmp(session, "wayland")) ||
        !GDK_IS_WAYLAND_DISPLAY(gdk_display_get_default()))
        return T("Start WinPoint Setup in een Wayland-sessie.", "Start WinPoint Setup in a Wayland session.");
    platform = python_system();
    if (platform == UNKNOWN)
        return T("Gebruik Ubuntu 26.04 of 26.10 met GNOME of een compatibele Arch- of Omarchy-sessie met Hyprland.",
                 "Use Ubuntu 26.04 or 26.10 with GNOME, or a compatible Arch or Omarchy session with Hyprland.");
    if (access("/usr/bin/pkexec", X_OK) || access(platform == UBUNTU ? APT : PACMAN, X_OK))
        return T("De pakketbeheerder of pkexec ontbreekt. Installeer Python 3 via je systeem en probeer opnieuw.",
                 "The package manager or pkexec is missing. Install Python 3 through your system and try again.");
    return NULL;
}

/* Allow Ubuntu dependency updates only after explicit review. Never change
 * existing Arch packages or refresh the sync database separately. */
static gboolean safe_plan(System os, const char *plan, const char *installed, GString *updates) {
    if (!plan || !*plan) return FALSE;
    gboolean target = FALSE;
    g_auto(GStrv) lines = g_strsplit(plan, "\n", -1);
    if (os == UBUNTU) {
        g_autoptr(GHashTable) fresh = g_hash_table_new_full(g_str_hash, g_str_equal, g_free, NULL);
        for (char **p = lines; *p; ++p) {
            if (g_str_has_prefix(*p, "Remv ") || g_str_has_prefix(*p, "Purg ") || strstr(*p, "DOWNGRADED"))
                return FALSE;
            gboolean configure = g_str_has_prefix(*p, "Conf ");
            if (!configure && !g_str_has_prefix(*p, "Inst ")) continue;
            const char *name = *p + 5, *end = strchr(name, ' ');
            if (!end || end == name) return FALSE;
            g_autofree char *pkg = g_strndup(name, end-name);
            if (configure) {
                if (!g_hash_table_contains(fresh, pkg)) return FALSE;
                continue;
            }
            /* An installed package has [old-version] before (new-version ... [arch]). */
            if (g_hash_table_contains(fresh, pkg)) return FALSE;
            if (end[1] != '(') {
                if (!strcmp(pkg, "python3") || !updates ||
                    !g_regex_match_simple("^[a-z0-9][a-z0-9.+:-]*$", pkg, 0, 0) ||
                    !g_regex_match_simple("^\\[[0-9A-Za-z+:.~-]+\\] \\([0-9A-Za-z+:.~-]+ ", end+1, 0, 0))
                    return FALSE;
                if (updates->len) g_string_append(updates, ", ");
                g_string_append(updates, pkg);
            }
            if (!strcmp(pkg, "python3")) target = TRUE;
            g_hash_table_add(fresh, g_steal_pointer(&pkg));
        }
    } else if (os == HYPRLAND && installed && *installed) {
        g_auto(GStrv) existing = g_strsplit(installed, "\n", -1);
        for (char **p = lines; *p; ++p) {
            if (!**p) continue;
            if (strpbrk(*p, " \t\r") || !strcmp(*p, "hyprland") ||
                g_strv_contains((const gchar *const *)existing, *p)) return FALSE;
            if (!strcmp(*p, "python")) target = TRUE;
        }
    }
    return target;
}

/* Fixed absolute commands only. pkexec handles all authentication through
 * the desktop agent. No terminal, shell, AppImage helper or script runs as root. */
static int package_command(GTask *task, const char *const *args, char **output) {
    GSubprocessFlags flags = G_SUBPROCESS_FLAGS_STDERR_PIPE |
        (output ? G_SUBPROCESS_FLAGS_STDOUT_PIPE : G_SUBPROCESS_FLAGS_STDOUT_SILENCE);
    g_autoptr(GSubprocessLauncher) launcher = g_subprocess_launcher_new(flags);
    g_subprocess_launcher_set_cwd(launcher, "/");
    g_subprocess_launcher_unsetenv(launcher, "APT_CONFIG");
    if (output) {
        g_subprocess_launcher_setenv(launcher, "LC_ALL", "C", TRUE);
        g_subprocess_launcher_unsetenv(launcher, "LANGUAGE");
    }
    g_autoptr(GError) error = NULL;
    g_autofree char *errors = NULL;
    g_autoptr(GSubprocess) proc = g_subprocess_launcher_spawnv(launcher, args, &error);
    int status = -1;
    if (proc && g_subprocess_communicate_utf8(proc, NULL, NULL, output, &errors, &error) &&
        g_subprocess_get_if_exited(proc)) status = g_subprocess_get_exit_status(proc);
    const char *detail = error ? error->message : errors;
    if (status && detail && *detail) {
        /* Keep package diagnostics in the wizard only. Repository URLs may contain credentials. */
        g_autoptr(GRegex) urls = g_regex_new("(?i)[a-z][a-z0-9+.-]*://\\S+", 0, 0, NULL);
        g_autofree char *clean = g_regex_replace_literal(urls, detail, -1, 0, "[URL]", 0, NULL);
        if (clean) g_object_set_data_full(G_OBJECT(task), "package-detail",
                                          g_utf8_substring(clean, 0, MIN(4096, g_utf8_strlen(clean, -1))), g_free);
    }
    return status;
}

static void install_python(GTask *task, gpointer source, gpointer data, GCancellable *unused) {
    (void)source; (void)unused;
    System os = GPOINTER_TO_INT(data);
    const char *apt_plan[] = {APT, "--simulate", APT_ARGS, NULL};
    const char *apt_install[] = {PKEXEC, APT, APT_ARGS, NULL};
    const char *list[] = {PACMAN, "-Qq", NULL};
    const char *arch_plan[] = {PACMAN, PACMAN_ARGS, "--print", "--print-format", "%n", "python", NULL};
    const char *arch_install[] = {PKEXEC, PACMAN, PACMAN_ARGS, "python", NULL};
    g_autofree char *installed = NULL, *plan = NULL;
    g_autoptr(GString) updates = g_string_new(NULL);
    const char *approved = g_object_get_data(G_OBJECT(task), "approved-plan");
    int status = -2;
    if ((os == UBUNTU || (os == HYPRLAND && package_command(task, list, &installed) == 0)) &&
        package_command(task, os == UBUNTU ? apt_plan : arch_plan, &plan) == 0 &&
        safe_plan(os, plan, installed, updates) && (!approved || !strcmp(approved, plan))) {
        PythonState state = python_state();
        if (state == PYTHON_OK) status = 0;
        else if (state == PYTHON_INCOMPLETE && updates->len && !approved) {
            g_object_set_data_full(G_OBJECT(task), "pending-plan", g_steal_pointer(&plan), g_free);
            g_object_set_data_full(G_OBJECT(task), "updates", g_strdup(updates->str), g_free);
            status = -3;
        } else if (state == PYTHON_INCOMPLETE) {
            status = package_command(task, os == UBUNTU ? apt_install : arch_install, NULL);
        }
    }
    g_task_return_int(task, status);
}
