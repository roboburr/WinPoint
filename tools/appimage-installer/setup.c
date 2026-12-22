/* WinPoint's graphical installer. The bundled backend owns the install protocol
 * and its terminal. This process stays unprivileged throughout. */
#define _GNU_SOURCE
#include <gtk/gtk.h>
#include <errno.h>
#include <fcntl.h>
#include <locale.h>
#include <pty.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/uio.h>
#include <sys/wait.h>
#include <termios.h>
#include <unistd.h>

#define PYTHON "/usr/bin/python3"
#define T(nl_text, en_text) (nl ? (nl_text) : (en_text))
typedef enum { PROBING, NEED_PYTHON, ADDING_PYTHON, READY, INSTALLING, DENIED, FAILED, DONE } Page;
typedef enum { UNKNOWN, UBUNTU, HYPRLAND } System;
typedef enum { CHECKING, DOWNLOADING, EXTRACTING, BUILDING, APPLYING, COMPLETED } Stage;
typedef enum { MIGRATION_NONE, MIGRATION_PAUSE, MIGRATION_CLOSE_APPS, MIGRATION_CLOSE_SESSION } Migration;

static gboolean nl, cancelling, structured_notice, session_starting;
static char *backend, *icon, *reason, *release, *notice, *warning, *session_launcher;
static Page page;
static Stage stage;
static System platform;
static Migration migration;
static char *migration_programs;
#include "python-setup.h"
static char *pending_python_plan;
static pid_t child;
static int terminal = -1;
static GString *line;
static gint64 last_input;

static GtkWindow *window;
static GtkWidget *language, *steps[3], *numbers[3], *title, *body;
static GtkWidget *panel, *spinner, *symbol, *summary, *message, *progress;
static GtkWidget *auth, *password, *send_button, *skip_button;
static GtkWidget *command, *command_text, *copy;
static GtkWidget *log_view, *log_box, *details, *cancel_button, *primary;
static GtkTextBuffer *log_buffer;

static const char css[] =
    "window.setup {background:#fff; color:#19283e; font-size:11pt;}"
    "headerbar {background:#fff; color:#132947; padding:6px 12px; box-shadow:none; border:none;}"
    ".brand {font-size:15pt; font-weight:700; color:#142846;}"
    ".steps {background:linear-gradient(110deg,#0b4aab,#0b69c8 67%,#087cd2); padding:22px 34px;}"
    ".steps label {color:#dfecff; font-weight:500; font-size:10.5pt;}"
    ".steps label.number {border:1px solid alpha(white,.7); border-radius:17px;"
        "min-width:30px; min-height:30px; color:white; font-weight:700;}"
    ".steps label.current {color:white; font-weight:700;}"
    ".steps label.number.current {background:white; color:#0851ad;}"
    ".steps separator {background:alpha(white,.38); min-height:1px; margin:0 6px;}"
    ".content {padding:26px 34px 22px;}"
    ".title {font-size:19pt; font-weight:700; color:#132947;}"
    ".body {color:#42536b; font-size:11pt;}"
    ".panel {border-radius:11px; background:#f0f6ff; border:1px solid #d6e5fc; padding:16px; margin-top:5px;}"
    ".panel .summary {font-weight:700; color:#123d74;}"
    ".panel .message {color:#2e4663; font-size:10.5pt;}"
    ".panel image, .panel spinner {color:#096acb;}"
    ".panel .badge {color:white; font-size:12pt; font-weight:700; border-radius:14px; min-width:26px; min-height:26px;}"
    ".success .badge {background:#0b7959;} .error .badge {background:#b23225;}"
    ".panel.success {background:#effaf6; border-color:#c3e8d9;}"
    ".success image, .success .summary {color:#096745;}"
    ".panel.error {background:#fff3f1; border-color:#f5cfca;}"
    ".error image, .error .summary {color:#a1291b;}"
    ".panel.warning {background:#fff8e6; border-color:#edcf82;}"
    ".warning .badge {background:#92600f;} .warning .summary {color:#78500d;}"
    ".footer {background:#f6f8fc; border-top:1px solid #e1e7f0; padding:16px 27px;}"
    ".footer button, .content button {border-radius:7px; color:#1e3551; background:#fff;"
        "box-shadow:none; border:1px solid #c8d3e2; padding:7px 17px; min-height:23px;}"
    ".footer button:hover, .content button:hover {background:#ecf3ff; border-color:#679ada;}"
    ".footer button.primary, .content button.primary {color:white; background:#0865cc;"
        "border-color:#0865cc; font-weight:600; min-width:106px;}"
    ".footer button.primary:hover, .content button.primary:hover {background:#0456b7;}"
    ".footer button.primary:disabled {background:#b4cadf; border-color:#b4cadf; color:#fff;}"
    ".footer button.details {background:none; color:#095fbb; border-color:transparent; padding:6px 8px;}"
    ".footer button.details:hover, .footer button.details:checked {background:#e5eefd;}"
    "button:focus-visible {outline:2px solid #0052b2; outline-offset:2px;}"
    ".command {background:#f3f6fa; padding:7px 10px; border-radius:8px;}"
    ".command label {font:10.5pt monospace; color:#14375c;}"
    ".log {border:1px solid #cad7e7; border-radius:7px;}"
    ".log textview, .log text {font:9.5pt monospace; background:#f9fbfe; color:#273c55;}"
    "progressbar trough {background:#dae6f5; min-height:5px; border-radius:4px;}"
    "progressbar progress {background:#0871ce; min-height:5px; border-radius:4px;}";

static void style(GtkWidget *widget, const char *name, gboolean on) {
    if (on) gtk_widget_add_css_class(widget, name);
    else gtk_widget_remove_css_class(widget, name);
}

static GtkWidget *add(GtkWidget *box, GtkWidget *item, const char *name) {
    if (name) gtk_widget_add_css_class(item, name);
    gtk_box_append(GTK_BOX(box), item);
    return item;
}

static GtkWidget *label(GtkWidget *box, const char *name, gboolean wrap) {
    GtkWidget *w = add(box, gtk_label_new(NULL), name);
    gtk_label_set_xalign(GTK_LABEL(w), 0);
    if (wrap) {
        gtk_label_set_wrap(GTK_LABEL(w), TRUE);
        gtk_label_set_wrap_mode(GTK_LABEL(w), PANGO_WRAP_WORD_CHAR);
        gtk_label_set_max_width_chars(GTK_LABEL(w), 56);
        gtk_widget_set_hexpand(w, TRUE);
        gtk_widget_set_halign(w, GTK_ALIGN_FILL);
    }
    return w;
}

static void text(GtkWidget *w, const char *s) {
    gtk_label_set_text(GTK_LABEL(w), s);
}

static void button_text(GtkWidget *w, const char *s) {
    gtk_button_set_label(GTK_BUTTON(w), s);
}

static void log_line(const char *s) {
    GtkTextIter end;
    gtk_text_buffer_get_end_iter(log_buffer, &end);
    gtk_text_buffer_insert(log_buffer, &end, s, -1);
    gtk_text_buffer_insert(log_buffer, &end, "\n", 1);
    int excess = gtk_text_buffer_get_char_count(log_buffer) - 65536;
    if (excess > 0) {
        GtkTextIter a, b;
        gtk_text_buffer_get_start_iter(log_buffer, &a);
        gtk_text_buffer_get_iter_at_offset(log_buffer, &b, excess);
        gtk_text_buffer_delete(log_buffer, &a, &b);
    }
    gtk_text_buffer_get_end_iter(log_buffer, &end);
    gtk_text_view_scroll_to_iter(GTK_TEXT_VIEW(log_view), &end, 0, TRUE, 0, 1);
}

static void toggle_details(GtkToggleButton *button, gpointer unused) {
    (void)unused;
    gboolean open = gtk_toggle_button_get_active(button);
    gtk_widget_set_visible(log_box, open);
    button_text(details, open ? T("Details verbergen", "Hide details") : T("Details tonen", "Show details"));
}

static void update_stage(Stage next) {
    const char *stages[] = {
        T("Systeem en nieuwste versie controleren", "Checking the system and latest release"),
        T("Broncode downloaden", "Downloading source code"),
        T("Download controleren en uitpakken", "Verifying and unpacking the download"),
        T("WinPoint op deze computer bouwen", "Building WinPoint on this computer"),
        T("WinPoint installeren", "Installing WinPoint"),
        T("Installatie afronden", "Finishing installation")
    };
    stage = next;
    if (stage >= APPLYING) cancelling = FALSE;
    gtk_widget_set_visible(cancel_button, stage < APPLYING);
    gtk_widget_set_sensitive(cancel_button, !cancelling);
    text(summary, stages[next]);
    text(message, next == BUILDING
         ? T("De eerste keer kan dit lang duren. Bij Details zie je de voortgang. Geef zo nodig toestemming voor ontbrekende bouwpakketten.",
             "The first build can take a while. See Details for progress. Approve the system prompt for missing build tools if needed.")
         : next == APPLYING
         ? T("Bevestig zo nodig de systeemvraag om toestemming.", "Approve the system prompt if it appears.")
         : T("Houd dit venster open tot de installatie klaar is.", "Keep this window open until setup finishes."));
    gtk_progress_bar_set_fraction(GTK_PROGRESS_BAR(progress), (next + 1.0) / (COMPLETED + 1.0));
    log_line(stages[next]);
}

static gboolean can_start_session(void) {
    return session_launcher && g_file_test(session_launcher, G_FILE_TEST_IS_EXECUTABLE);
}

static void show_page(Page next) {
    page = next;
    gboolean busy = page == PROBING || page == INSTALLING || page == ADDING_PYTHON;
    gboolean error = page == FAILED || page == DENIED;
    gboolean hypr = platform == HYPRLAND;
    gboolean advisory = page == NEED_PYTHON || (page == DONE && warning != NULL) ||
                        (page == READY && migration != MIGRATION_NONE);
    gboolean graphical_start = page == DONE && hypr && can_start_session();
    int current = page == DONE ? 2 : (page == INSTALLING || page == FAILED ? 1 : 0);
    const char *names[] = {T("Systeemcontrole", "System check"), T("Installatie", "Installation"), T("Voltooien", "Finish")};
    gtk_window_set_title(window, T("WinPoint installeren", "WinPoint Setup"));
    gtk_window_set_deletable(window, !busy);
    gtk_widget_set_sensitive(language, !busy);
    for (int i = 0; i < 3; i++) {
        char digit[] = {(char)('1'+i), 0};
        text(steps[i], names[i]);
        text(numbers[i], i < current || page == DONE ? "✓" : digit);
        style(steps[i], "current", current == i);
        style(numbers[i], "current", current == i);
    }
    style(panel, "error", error);
    style(panel, "success", (page == READY || page == DONE) && !advisory);
    style(panel, "warning", advisory);
    gtk_widget_set_visible(spinner, busy);
    gtk_spinner_set_spinning(GTK_SPINNER(spinner), busy);
    gtk_widget_set_visible(symbol, !busy);
    text(symbol, error || advisory ? "!" : "✓");
    gtk_widget_set_visible(progress, page == INSTALLING);
    gtk_widget_set_visible(command, page == DONE && hypr && !graphical_start);
    gtk_widget_set_visible(auth, FALSE);
    gtk_editable_set_text(GTK_EDITABLE(password), "");
    gtk_widget_set_sensitive(primary, !busy);
    gtk_widget_set_visible(cancel_button, (page != DONE && page != INSTALLING && page != ADDING_PYTHON) || graphical_start);
    gtk_widget_set_sensitive(cancel_button, !busy);
    button_text(cancel_button, error ? T("Sluiten", "Close") : graphical_start ? T("Later", "Later") : T("Annuleren", "Cancel"));
    button_text(primary, error ? T("Opnieuw proberen", "Try again") :
                page == NEED_PYTHON ? T("Python installeren", "Install Python") :
                page == ADDING_PYTHON ? T("Bezig…", "Installing…") :
                graphical_start ? T("WinPoint starten", "Start WinPoint") : page == DONE ? T("Voltooien", "Finish") :
                page == INSTALLING ? T("Bezig…", "Installing…") :
                page == READY && (migration == MIGRATION_CLOSE_APPS || migration == MIGRATION_CLOSE_SESSION) ? T("Opnieuw controleren", "Check again") :
                page == READY && migration == MIGRATION_PAUSE ? T("WinPoint pauzeren en installeren", "Pause WinPoint and install") :
                T("Installeren", "Install"));
    button_text(copy, T("Kopiëren", "Copy"));
    button_text(send_button, T("Bevestigen", "Submit"));
    button_text(skip_button, T("Annuleren", "Cancel"));
    gtk_password_entry_set_show_peek_icon(GTK_PASSWORD_ENTRY(password), FALSE);
    g_object_set(password, "placeholder-text", T("Wachtwoord", "Password"), NULL);
    toggle_details(GTK_TOGGLE_BUTTON(details), NULL);

    if (page == PROBING || page == READY) {
        text(title, T("Welkom bij WinPoint", "Welcome to WinPoint"));
        text(body, T("De wizard controleert de nieuwste broncode en bouwt WinPoint op deze computer. De eerste keer kan dit lang duren.",
                     "Setup verifies the latest source code and builds WinPoint on this computer. The first build can take a while."));
        if (page == PROBING) {
            text(summary, T("Je systeem wordt gecontroleerd…", "Checking your system…"));
            text(message, T("We controleren welke installatie bij dit systeem past.", "Checking which installation is available for this system."));
        } else if (migration == MIGRATION_CLOSE_APPS) {
            text(summary, T("Sluit eerst de WinPoint-apps", "First close the WinPoint apps"));
            g_autofree char *open_apps = g_strdup_printf(
                T("Sla je werk op en sluit deze apps: %s. Klik daarna op Opnieuw controleren.",
                  "Save your work and close these apps: %s. Then select Check again."),
                migration_programs && *migration_programs ? migration_programs : "WinPoint");
            text(message, open_apps);
        } else if (migration == MIGRATION_CLOSE_SESSION) {
            text(summary, T("WinPoint moet eerst worden afgesloten", "WinPoint must be stopped first"));
            text(message, T("WinPoint kan in deze sessie niet automatisch worden gepauzeerd. Meld je af en aan in Ubuntu of schakel WinPoint op Omarchy uit. Klik daarna op Opnieuw controleren.",
                            "WinPoint cannot be paused automatically in this session. Sign out and into Ubuntu or stop WinPoint on Omarchy. Then select Check again."));
        } else if (migration == MIGRATION_PAUSE) {
            text(summary, T("WinPoint is nog actief", "WinPoint is still running"));
            text(message, T("De taakbalk wordt tijdens de installatie tijdelijk gepauzeerd. Je bureaubladsessie blijft actief. Als de installatie mislukt of wordt geannuleerd, wordt de vorige taakbalk hersteld. Meld je na een geslaagde installatie af en weer aan.",
                            "Your taskbar will be paused during installation. Your desktop session stays active. If setup is cancelled or fails, the previous taskbar will be restored. Sign out and back in after a successful installation."));
        } else {
            text(summary, hypr ? T("Klaar voor installatie op Hyprland", "Ready to install on Hyprland")
                               : T("Klaar voor installatie op Ubuntu", "Ready to install on Ubuntu"));
            text(message, hypr
                ? T("Je kiest na de installatie zelf wanneer je WinPoint start. Voor extra onderdelen kan een wachtwoord nodig zijn.",
                    "You choose when to start WinPoint after setup. Extra components may require a password.")
                : T("WinPoint wordt je voorkeur bij het aanmelden. Ubuntu blijft beschikbaar. Voor deze stap kan een beheerderswachtwoord nodig zijn.",
                    "WinPoint becomes your preferred login session. Ubuntu stays available. This step may require an administrator password."));
        }
    } else if (page == NEED_PYTHON || page == ADDING_PYTHON) {
        text(title, T("Volledige versie van Python 3 nodig", "Full Python 3 installation required"));
        text(body, T("WinPoint gebruikt Python 3 om het installatiepakket te downloaden, te controleren en te installeren.",
                     "WinPoint uses Python 3 to download, verify and install the WinPoint package."));
        if (page == NEED_PYTHON) {
            text(summary, hypr ? T("Python installeren met pacman?", "Install Python with pacman?")
                               : T("Python installeren met APT?", "Install Python with APT?"));
            text(message, T("De pakketbeheerder installeert Python 3 en ontbrekende afhankelijkheden voor alle gebruikers. Geef hiervoor toestemming via het systeem. Daarna kies je zelf of je WinPoint installeert.",
                            "Your package manager will install Python 3 and missing dependencies for all users. Approve the system prompt to proceed. You can decide whether to install WinPoint afterwards."));
        } else {
            text(summary, T("Python 3 installeren", "Installing Python 3"));
            text(message, T("Je kunt het toestemmingsvenster van je systeem annuleren. Laat de pakketbeheerder daarna zijn werk afmaken.",
                            "You can cancel the system permission prompt. Once approved, let the package manager finish."));
        }
    } else if (page == INSTALLING) {
        text(title, T("WinPoint wordt geïnstalleerd", "Installing WinPoint"));
        text(body, T("De wizard downloadt en controleert de broncode. Bij Details kun je de bouw en installatie volgen.",
                     "Setup downloads and verifies the source code. Open Details to follow the build and installation."));
        update_stage(CHECKING);
    } else if (error) {
        text(title, page == DENIED ? T("Installatie niet mogelijk", "Cannot start installation")
                                   : cancelling ? T("Installatie geannuleerd", "Installation cancelled")
                                   : T("Installatie niet voltooid", "Installation did not finish"));
        text(body, page == DENIED
            ? T("De systeemcontrole is gestopt. Los het onderstaande probleem op en probeer het opnieuw.",
                "The system check stopped. Resolve the issue below and try again.")
            : T("Bekijk de melding en de details. Je kunt de systeemcontrole opnieuw uitvoeren.",
                "Review the message and details below. You can run the system check again."));
        text(summary, page == DENIED ? T("Systeemcontrole", "System check") : cancelling
                ? T("Installatie gestopt", "Setup stopped") : T("Fout bij de installatie", "Installation error"));
        g_autofree char *shortened = reason && g_utf8_strlen(reason, -1) > 260 ? g_utf8_substring(reason, 0, 255) : NULL;
        g_autofree char *excerpt = shortened ? g_strconcat(shortened, "…", NULL) : NULL;
        text(message, excerpt ? excerpt : reason);
        gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(details), page == FAILED || excerpt != NULL);
    } else {
        text(title, T("WinPoint is geïnstalleerd", "WinPoint is installed"));
        text(body, graphical_start
            ? T("Start WinPoint nu vanuit de wizard. WinPoint wordt dan ook bij je volgende aanmeldingen automatisch gestart.",
                "Start WinPoint from setup now. WinPoint will also start automatically at future sign-ins.")
            : hypr
            ? T("Je huidige sessie blijft actief. Wil je WinPoint nu en bij de volgende aanmelding starten? Voer dan deze opdracht uit in een Hyprland-terminal.",
                "Your current session stays active. To start WinPoint now and at future logins, run this command in a Hyprland terminal.")
            : T("Meld je af en weer aan. Kies zo nodig WinPoint via het tandwiel nadat je je naam hebt geselecteerd.",
                "Sign out and back in. If needed, select your name and choose WinPoint from the gear menu."));
        text(summary, release ? release : T("Installatie voltooid", "Installation complete"));
        g_autofree char *plugin_result = hypr && structured_notice && notice && !advisory
            ? g_strdup_printf("%s\n%s", notice,
                T("Meld je na een update eerst af en weer aan.", "After an update, sign out and back in first.")) : NULL;
        text(message, advisory ? warning : plugin_result ? plugin_result : hypr
            ? T("Meld je na een update eerst af en weer aan. Kijk bij Details of er meldingen zijn over de optionele Hyprland-plug-in.",
                "After an update, sign out and back in first. Check Details for messages about the optional Hyprland plugin.")
            : T("Via hetzelfde tandwiel kun je altijd weer Ubuntu kiezen.", "Use the same gear menu to choose Ubuntu again."));
        if (advisory) gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(details), TRUE);
    }
    if (!busy) gtk_widget_grab_focus(primary);
}

static void report_notice(const char *message_text, gboolean problem) {
    g_free(notice);
    notice = g_strdup(message_text);
    if (problem) {
        g_free(warning);
        warning = g_strdup(message_text);
        style(panel, "warning", TRUE);
    }
    if (!cancelling && !gtk_widget_get_visible(auth)) text(message, notice);
    log_line(notice);
}

static void handle_line(void) {
    g_autofree char *data = g_utf8_make_valid(line->str, line->len);
    g_string_truncate(line, 0);
    g_strchomp(data);
    if (!*data) return;
    if (page == PROBING && !strcmp(data, "WINPOINT_PROBE_OK ubuntu"))
        platform = UBUNTU;
    else if (page == PROBING && !strcmp(data, "WINPOINT_PROBE_OK hyprland"))
        platform = HYPRLAND;
    else if (page == PROBING && g_str_has_prefix(data, "WINPOINT_MIGRATION ")) {
        g_auto(GStrv) fields = g_strsplit(data + strlen("WINPOINT_MIGRATION "), " ", 2);
        if (!fields[0]) return;
        if (!strcmp(fields[0], "pause")) migration = MIGRATION_PAUSE;
        else if (!strcmp(fields[0], "blocked")) migration = MIGRATION_CLOSE_APPS;
        else if (!strcmp(fields[0], "session")) migration = MIGRATION_CLOSE_SESSION;
        else return;
        g_free(migration_programs);
        migration_programs = g_strdup(fields[1]);
    } else if (page == PROBING && g_str_has_prefix(data, "WINPOINT_MIGRATION_DETAILS ")) {
        log_line(data + strlen("WINPOINT_MIGRATION_DETAILS "));
    } else if (g_str_has_prefix(data, "WINPOINT_ERROR ")) {
        g_free(reason);
        reason = g_strdup(data + strlen("WINPOINT_ERROR "));
        log_line(reason);
    } else if (page == INSTALLING && g_str_has_prefix(data, "WINPOINT_NOTICE ")) {
        structured_notice = stage == APPLYING;
        report_notice(data + strlen("WINPOINT_NOTICE "), FALSE);
    } else if (page == INSTALLING && g_str_has_prefix(data, "WINPOINT_WARNING ")) {
        structured_notice = stage == APPLYING;
        report_notice(data + strlen("WINPOINT_WARNING "), TRUE);
    } else if (page == INSTALLING && g_str_has_prefix(data, "WINPOINT_RELEASE ")) {
        g_auto(GStrv) fields = g_strsplit(data + strlen("WINPOINT_RELEASE "), " ", 3);
        if (g_strv_length(fields) != 2 || !g_regex_match_simple("^[0-9]+\\.[0-9]+\\.[0-9]+$", fields[0], 0, 0)) return;
        guint64 bytes;
        if (!g_ascii_string_to_unsigned(fields[1], 10, 1, G_MAXUINT64, &bytes, NULL)) return;
        g_autofree char *size = g_format_size(bytes);
        g_free(release);
        release = g_strdup_printf("WinPoint %s  ·  %s", fields[0], size);
        text(body, release);
        log_line(release);
    } else if (page == INSTALLING && g_str_has_prefix(data, "WINPOINT_STAGE ")) {
        const char *names[] = {"checking", "downloading", "extracting", "building", "installing", "completed"};
        for (int i = 0; i <= COMPLETED; ++i)
            if (!strcmp(data + strlen("WINPOINT_STAGE "), names[i]) && (int)stage < i) update_stage(i);
    } else {
        log_line(data);
    }
}

/* The terminal is private. Read only the child's output. Never forward a
 * password while the terminal is echoing or after the child has exited. */
static gboolean protected_prompt(void) {
    struct termios mode;
    return child > 0 && page == INSTALLING && (stage == BUILDING || stage == APPLYING) && terminal >= 0 &&
           tcgetattr(terminal, &mode) == 0 && !(mode.c_lflag & ECHO) &&
           (mode.c_iflag & ICRNL); /* sudo's raw relay during pacman is not a password prompt */
}

static void send_secret(GtkWidget *sender, gpointer unused) {
    (void)unused;
    gboolean stop = sender == skip_button;
    const char *value = gtk_editable_get_text(GTK_EDITABLE(password));
    const size_t length = strlen(value);
    if (!stop && (!length || length > 4094)) return;
    if (protected_prompt()) {
        struct iovec pieces[] = {{(void *)value, stop ? 0 : length}, {stop ? "\004" : "\n", 1}};
        ssize_t written = writev(terminal, pieces, 2);
        if (written == (ssize_t)(stop ? 1 : length + 1))
            last_input = g_get_monotonic_time();
    }
    gtk_editable_set_text(GTK_EDITABLE(password), "");
    gtk_widget_set_visible(auth, FALSE);
    text(message, notice ? notice : T("Wacht tot de installatie klaar is.", "Please wait while setup continues."));
}

static void drain_output(void) {
    char buf[4096];
    for (int n = 0; n < 64; n++) {
        ssize_t count = read(terminal, buf, sizeof(buf));
        if (count < 0 && errno == EINTR) continue;
        if (count <= 0) return; /* No pending data or PTY closed. */
        for (ssize_t i = 0; i < count; ++i) {
            unsigned char c = buf[i];
            if (c == '\r' || c == '\n') handle_line();
            else if ((c >= 32 || c == '\t') && line->len < 32768) g_string_append_c(line, (char)c);
        }
    }
}

static void failure(const char *s) {
    if (!reason) {
        reason = g_strdup(s);
        log_line(reason);
    }
    show_page(page == PROBING || page == ADDING_PYTHON ? DENIED : FAILED);
}

static gboolean poll_backend(gpointer unused) {
    (void)unused;
    int status = 0;
    drain_output();
    pid_t pid = waitpid(child, &status, WNOHANG);
    if (!pid || (pid < 0 && errno == EINTR)) {
        gboolean prompt = protected_prompt() && g_get_monotonic_time() - last_input > 900000;
        if (gtk_widget_get_visible(auth) != prompt) {
            gtk_editable_set_text(GTK_EDITABLE(password), "");
            gtk_widget_set_visible(auth, prompt);
            if (prompt) {
                text(message, T("Het installatieprogramma vraagt om je systeemwachtwoord.",
                                "The installer is requesting your system password."));
                gtk_widget_grab_focus(password);
            }
        }
        return G_SOURCE_CONTINUE;
    }
    child = 0;
    drain_output();
    if (line->len) handle_line();
    close(terminal);
    terminal = -1;
    gboolean probe = page == PROBING;
    if (pid < 0 || !WIFEXITED(status) || WEXITSTATUS(status) != 0 || reason) {
        cancelling = !probe && pid > 0 && WIFEXITED(status) && WEXITSTATUS(status) == 130;
        g_autofree char *why = pid > 0 && WIFEXITED(status)
            ? g_strdup_printf(T("Het installatieprogramma stopte met foutcode %d.", "The installer exited with error code %d."), WEXITSTATUS(status))
            : g_strdup(T("Het installatieprogramma is onverwacht gestopt.", "The installer stopped unexpectedly."));
        failure(probe && !reason
            ? T("Controleer of de systeemversie van Python 3 en de standaardbibliotheek volledig zijn geïnstalleerd.",
                "Check that the system version of Python 3 and its standard library are fully installed.") : why);
    } else if ((probe && platform == UNKNOWN) || (!probe && stage != COMPLETED)) {
        failure(T("Het installatieprogramma heeft de stap niet bevestigd.", "The installer did not confirm completion."));
    } else {
        if (probe) log_line(platform == UBUNTU ? "Ubuntu / GNOME" : "Hyprland");
        show_page(probe ? READY : DONE);
    }
    return G_SOURCE_REMOVE;
}

static void run_backend(gboolean probe) {
    if (child > 0 || page == ADDING_PYTHON || (!probe && page != READY)) return;
    cancelling = FALSE;
    structured_notice = FALSE;
    g_clear_pointer(&pending_python_plan, g_free);
    g_clear_pointer(&reason, g_free);
    g_clear_pointer(&release, g_free);
    g_clear_pointer(&notice, g_free);
    g_clear_pointer(&warning, g_free);
    g_string_truncate(line, 0);
    gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(details), FALSE);
    gtk_text_buffer_set_text(log_buffer, "", 0);
    if (probe) {
        platform = UNKNOWN;
        migration = MIGRATION_NONE;
        g_clear_pointer(&migration_programs, g_free);
    }
    show_page(probe ? PROBING : INSTALLING);
    if (access(backend, R_OK)) {
        failure(T("Het installatiebestand ontbreekt. Download WinPoint Setup opnieuw.",
                  "The installer file is missing. Download WinPoint Setup again."));
        return;
    }
    if (!native_host()) {
        failure(T("Gebruik een 64-bits Linux-systeem op ARM64 of x86-64.",
                  "Use 64-bit Linux on ARM64 or x86-64."));
        return;
    }
    PythonState state = python_state();
    if (state != PYTHON_OK) {
        if (state == PYTHON_ERROR || !probe) {
            failure(T("Herstel de systeemversie van Python 3 en probeer het opnieuw.",
                      "Repair your system Python 3 and try again."));
        } else {
            const char *why = python_preflight();
            if (why) failure(why);
            else show_page(NEED_PYTHON);
        }
        return;
    }
    char *args[] = {PYTHON, "-I", "-B", backend, probe ? "probe" : "install", "--lang", T("nl", "en"),
                    !probe && migration == MIGRATION_PAUSE ? "--pause-winpoint" : NULL, NULL};
    struct winsize size = {.ws_row=30, .ws_col=95};
    child = forkpty(&terminal, NULL, NULL, &size);
    if (child == 0) {
        execv(PYTHON, args);
        _exit(127);
    }
    if (child < 0) {
        child = 0;
        failure(T("Er is geen privéterminal beschikbaar voor de installatie.", "A private terminal is unavailable for setup."));
        return;
    }
    fcntl(terminal, F_SETFD, FD_CLOEXEC);
    fcntl(terminal, F_SETFL, O_NONBLOCK);
    g_timeout_add(65, poll_backend, NULL);
}

static void python_finished(GObject *source, GAsyncResult *result, gpointer unused) {
    (void)source; (void)unused;
    int status = g_task_propagate_int(G_TASK(result), NULL);
    if (!status && python_state() == PYTHON_OK) {
        show_page(PROBING);
        run_backend(TRUE);
        return;
    }
    if (status == -3) {
        pending_python_plan = g_object_steal_data(G_OBJECT(result), "pending-plan");
        show_page(NEED_PYTHON);
        text(summary, T("Ubuntu moet ook deze pakketten bijwerken.", "Ubuntu also needs to update these packages."));
        text(message, g_object_get_data(G_OBJECT(result), "updates"));
        button_text(primary, T("Akkoord en installeren", "Approve and install"));
        return;
    }
    const char *detail = g_object_get_data(G_OBJECT(result), "package-detail");
    if (detail) log_line(detail);
    if (status == 126)
        failure(T("Je hebt de toestemming geannuleerd. Je kunt het opnieuw proberen of afsluiten.",
                  "You cancelled the permission request. You can try again or close setup."));
    else if (status == 127)
        failure(T("Geen toestemming ontvangen. Controleer of je systeem een beheerderswachtwoord kan vragen.",
                  "Permission was not granted. Check that your desktop can show an administrator prompt."));
    else if (status == -2)
        failure(T("Geen veilig installatieplan voor Python gevonden. Controleer de pakketbeheerder en probeer opnieuw.",
                  "Setup could not confirm a safe Python installation plan. Check your package manager and try again."));
    else
        failure(T("Python 3 is niet beschikbaar na de installatiepoging. Controleer je internetverbinding en pakketbeheerder en probeer het opnieuw.",
                  "Python 3 is still unavailable. Check your internet connection and package manager, then try again."));
}

static void request_python(void) {
    System consent = platform;
    show_page(ADDING_PYTHON);
    const char *why = python_preflight();
    if (why || platform != consent) {
        failure(why ? why : T("De sessie is veranderd. Controleer je systeem opnieuw.",
                              "The session changed. Run the system check again."));
        return;
    }
    PythonState state = python_state();
    if (state == PYTHON_ERROR) {
        failure(T("Herstel de systeemversie van Python 3 en probeer het opnieuw.",
                  "Repair your system Python 3 and try again."));
        return;
    }
    if (state == PYTHON_OK) {
        show_page(PROBING);
        run_backend(TRUE);
        return;
    }
    g_autoptr(GTask) task = g_task_new(NULL, NULL, python_finished, NULL);
    g_object_set_data_full(G_OBJECT(task), "approved-plan", g_steal_pointer(&pending_python_plan), g_free);
    g_task_set_task_data(task, GINT_TO_POINTER(platform), NULL);
    g_task_run_in_thread(task, install_python);
}

static void session_failed(const char *error) {
    session_starting = FALSE;
    gtk_window_set_deletable(window, TRUE);
    gtk_widget_set_sensitive(language, TRUE);
    gtk_widget_set_sensitive(primary, TRUE);
    gtk_widget_set_sensitive(cancel_button, TRUE);
    button_text(primary, T("Opnieuw starten", "Try again"));
    button_text(cancel_button, T("Sluiten", "Close"));
    style(panel, "success", FALSE);
    style(panel, "warning", FALSE);
    style(panel, "error", TRUE);
    text(symbol, "!");
    text(summary, T("WinPoint kon niet worden gestart", "WinPoint could not start"));
    text(message, error && g_strrstr(error, "session switch")
         ? T("Automatisch starten kon niet worden ingesteld. Installeer WinPoint opnieuw op Omarchy en probeer het nog eens.",
             "Automatic startup could not be configured. Install WinPoint again on Omarchy and try once more.")
         : T("Je installatie is voltooid. Klik op Opnieuw starten. Als het probleem blijft bestaan, bekijk dan Details.",
             "Setup is complete. Select Try again. If the problem persists, review Details."));
    log_line(error && *error ? error : T("De launcher gaf een fout terug.", "The launcher returned an error."));
    gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(details), TRUE);
    gtk_widget_set_visible(command, TRUE);
}

static void session_finished(GObject *source, GAsyncResult *result, gpointer unused) {
    (void)unused;
    GSubprocess *process = G_SUBPROCESS(source);
    g_autoptr(GError) error = NULL;
    g_autofree char *output = NULL, *diagnostic = NULL;
    gboolean completed = g_subprocess_communicate_utf8_finish(process, result, &output, &diagnostic, &error);
    if (!completed || !g_subprocess_get_successful(process)) {
        session_failed(error ? error->message : diagnostic && *diagnostic ? diagnostic : output);
        return;
    }
    session_starting = FALSE;
    gtk_window_set_deletable(window, TRUE);
    gtk_window_close(window);
}

static void start_session(void) {
    g_autoptr(GError) error = NULL;
    g_autoptr(GSubprocess) process = g_subprocess_new(G_SUBPROCESS_FLAGS_STDOUT_PIPE | G_SUBPROCESS_FLAGS_STDERR_PIPE,
                                                    &error, session_launcher, "--session-on", NULL);
    if (!process) {
        session_failed(error->message);
        return;
    }
    session_starting = TRUE;
    gtk_window_set_deletable(window, FALSE);
    gtk_widget_set_sensitive(language, FALSE);
    gtk_widget_set_sensitive(primary, FALSE);
    gtk_widget_set_sensitive(cancel_button, FALSE);
    button_text(primary, T("WinPoint wordt gestart…", "Starting WinPoint…"));
    g_subprocess_communicate_utf8_async(process, NULL, NULL, session_finished, NULL);
}

static void action(GtkButton *button, gpointer unused) {
    (void)unused;
    if (GTK_WIDGET(button) == cancel_button && child > 0 && page == INSTALLING &&
        stage < APPLYING && !cancelling) {
        /* Only the Python supervisor receives this signal. During compilation it
         * requests a cooperative stop. The installer cannot be interrupted here. */
        if (kill(child, SIGINT) == 0) {
            cancelling = TRUE;
            gtk_widget_set_sensitive(cancel_button, FALSE);
            text(summary, T("Annulering aangevraagd…", "Cancellation requested…"));
            if (stage == BUILDING && !gtk_widget_get_visible(auth))
                text(message, T("Een actieve pakketinstallatie wordt eerst afgemaakt.",
                                "Any package installation in progress will finish first."));
        }
        return;
    }
    if (child > 0 || session_starting || page == ADDING_PYTHON) return;
    if (page == DONE && GTK_WIDGET(button) == primary && platform == HYPRLAND && can_start_session()) {
        start_session();
    } else if (GTK_WIDGET(button) == cancel_button || page == DONE) gtk_window_close(window);
    else if (page == NEED_PYTHON) request_python();
    else run_backend(page != READY || migration == MIGRATION_CLOSE_APPS || migration == MIGRATION_CLOSE_SESSION);
}

static gboolean escape(GtkEventControllerKey *keys, guint key, guint code, GdkModifierType modifiers, gpointer unused) {
    (void)keys; (void)code; (void)modifiers; (void)unused;
    if (key != GDK_KEY_Escape) return FALSE;
    if (child <= 0 && !session_starting && page != ADDING_PYTHON) gtk_window_close(window);
    return TRUE;
}

static gboolean prevent_close(GtkWindow *w, gpointer unused) {
    (void)w; (void)unused;
    return child > 0 || session_starting || page == ADDING_PYTHON;
}

static void change_language(GObject *dropdown, GParamSpec *spec, gpointer unused) {
    (void)spec; (void)unused;
    if (child > 0 || session_starting || page == ADDING_PYTHON) return;
    nl = gtk_drop_down_get_selected(GTK_DROP_DOWN(dropdown)) == 0;
    if (page == DONE) show_page(DONE);
    else run_backend(TRUE);
}

static void copy_command(GtkButton *button, gpointer unused) {
    (void)unused;
    gdk_clipboard_set_text(gtk_widget_get_clipboard(GTK_WIDGET(button)), gtk_label_get_text(GTK_LABEL(command_text)));
    button_text(copy, T("Gekopieerd", "Copied"));
}

static void activate(GtkApplication *app, gpointer unused) {
    (void)unused;
    window = GTK_WINDOW(gtk_application_window_new(app));
    gtk_window_set_default_size(window, 726, 462);
    gtk_widget_add_css_class(GTK_WIDGET(window), "setup");
    g_signal_connect(window, "close-request", G_CALLBACK(prevent_close), NULL);
    GtkEventController *keys = gtk_event_controller_key_new();
    g_signal_connect(keys, "key-pressed", G_CALLBACK(escape), NULL);
    gtk_widget_add_controller(GTK_WIDGET(window), keys);
    GtkCssProvider *provider = gtk_css_provider_new();
    gtk_css_provider_load_from_string(provider, css);
    gtk_style_context_add_provider_for_display(gtk_widget_get_display(GTK_WIDGET(window)),
        GTK_STYLE_PROVIDER(provider), GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
    g_object_unref(provider);

    GtkHeaderBar *bar = GTK_HEADER_BAR(gtk_header_bar_new());
    gtk_header_bar_set_decoration_layout(bar, ":close");
    gtk_header_bar_set_title_widget(bar, gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0));
    gtk_window_set_titlebar(window, GTK_WIDGET(bar));
    GtkWidget *logo = gtk_image_new_from_file(icon);
    gtk_image_set_pixel_size(GTK_IMAGE(logo), 35);
    gtk_header_bar_pack_start(bar, logo);
    GtkWidget *brand = gtk_label_new("WinPoint");
    gtk_widget_add_css_class(brand, "brand");
    gtk_header_bar_pack_start(bar, brand);
    const char *languages[] = {"Nederlands", "English", NULL};
    language = gtk_drop_down_new_from_strings(languages);
    gtk_drop_down_set_selected(GTK_DROP_DOWN(language), nl ? 0 : 1);
    gtk_header_bar_pack_end(bar, language);
    g_signal_connect(language, "notify::selected", G_CALLBACK(change_language), NULL);

    GtkWidget *page_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_window_set_child(window, page_box);
    GtkWidget *strip = add(page_box, gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 12), "steps");
    for (int i = 0; i < 3; ++i) {
        if (i) {
            GtkWidget *rule = add(strip, gtk_separator_new(GTK_ORIENTATION_HORIZONTAL), NULL);
            gtk_widget_set_valign(rule, GTK_ALIGN_CENTER);
            gtk_widget_set_hexpand(rule, TRUE);
        }
        numbers[i] = label(strip, "number", FALSE);
        gtk_label_set_xalign(GTK_LABEL(numbers[i]), .5);
        steps[i] = label(strip, NULL, FALSE);
    }
    GtkWidget *content = add(page_box, gtk_box_new(GTK_ORIENTATION_VERTICAL, 12), "content");
    gtk_widget_set_vexpand(content, TRUE);
    title = label(content, "title", TRUE);
    body = label(content, "body", TRUE);
    panel = add(content, gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 14), "panel");
    spinner = add(panel, gtk_spinner_new(), NULL);
    gtk_widget_set_size_request(spinner, 24, 24);
    gtk_widget_set_valign(spinner, GTK_ALIGN_START);
    symbol = label(panel, "badge", FALSE);
    gtk_label_set_xalign(GTK_LABEL(symbol), .5);
    gtk_widget_set_valign(symbol, GTK_ALIGN_START);
    GtkWidget *status = add(panel, gtk_box_new(GTK_ORIENTATION_VERTICAL, 6), NULL);
    summary = label(status, "summary", TRUE);
    message = label(status, "message", TRUE);
    gtk_label_set_selectable(GTK_LABEL(message), TRUE);
    progress = add(content, gtk_progress_bar_new(), NULL);
    command = add(content, gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10), "command");
    command_text = label(command, NULL, TRUE);
    gtk_label_set_selectable(GTK_LABEL(command_text), TRUE);
    g_autofree char *quoted = g_shell_quote(session_launcher);
    g_autofree char *cmd = g_strconcat(quoted, " --session-on", NULL);
    text(command_text, cmd);
    copy = add(command, gtk_button_new(), NULL);
    g_signal_connect(copy, "clicked", G_CALLBACK(copy_command), NULL);

    auth = add(content, gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10), NULL);
    password = add(auth, gtk_password_entry_new(), NULL);
    gtk_widget_set_hexpand(password, TRUE);
    skip_button = add(auth, gtk_button_new(), NULL);
    send_button = add(auth, gtk_button_new(), "primary");
    g_signal_connect(password, "activate", G_CALLBACK(send_secret), NULL);
    g_signal_connect(skip_button, "clicked", G_CALLBACK(send_secret), NULL);
    g_signal_connect(send_button, "clicked", G_CALLBACK(send_secret), NULL);

    log_box = add(content, gtk_scrolled_window_new(), "log");
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(log_box), GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
    gtk_scrolled_window_set_min_content_height(GTK_SCROLLED_WINDOW(log_box), 112);
    log_view = gtk_text_view_new();
    gtk_text_view_set_editable(GTK_TEXT_VIEW(log_view), FALSE);
    gtk_text_view_set_wrap_mode(GTK_TEXT_VIEW(log_view), GTK_WRAP_WORD_CHAR);
    gtk_text_view_set_left_margin(GTK_TEXT_VIEW(log_view), 10);
    gtk_text_view_set_right_margin(GTK_TEXT_VIEW(log_view), 10);
    gtk_text_view_set_top_margin(GTK_TEXT_VIEW(log_view), 8);
    gtk_text_view_set_bottom_margin(GTK_TEXT_VIEW(log_view), 8);
    log_buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(log_view));
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(log_box), log_view);

    GtkWidget *footer = add(page_box, gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10), "footer");
    details = add(footer, gtk_toggle_button_new(), "details");
    g_signal_connect(details, "toggled", G_CALLBACK(toggle_details), NULL);
    GtkWidget *space = add(footer, gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0), NULL);
    gtk_widget_set_hexpand(space, TRUE);
    cancel_button = add(footer, gtk_button_new(), NULL);
    primary = add(footer, gtk_button_new(), "primary");
    g_signal_connect(cancel_button, "clicked", G_CALLBACK(action), NULL);
    g_signal_connect(primary, "clicked", G_CALLBACK(action), NULL);
    run_backend(TRUE);
    gtk_window_present(window);
}

int main(int argc, char **argv) {
    setlocale(LC_ALL, "");
    nl = g_str_has_prefix(g_get_language_names()[0], "nl");
    gboolean self_test = FALSE;
    for (int i = 1; i < argc; ++i) {
        if (!strcmp(argv[i], "--help") || !strcmp(argv[i], "-h")) {
            puts("WinPoint Setup [--lang nl|en] [--self-test]");
            return 0;
        } else if (!strcmp(argv[i], "--self-test")) self_test = TRUE;
        else if (!strcmp(argv[i], "--lang") && i + 1 < argc && (!strcmp(argv[i+1], "nl") || !strcmp(argv[i+1], "en")))
            nl = !strcmp(argv[++i], "nl");
        else return 2;
    }
    g_autofree char *exe = g_file_read_link("/proc/self/exe", NULL);
    if (!exe) return 1;
    g_autofree char *dir = g_path_get_dirname(exe);
    backend = g_build_filename(dir, "backend.py", NULL);
    icon = g_build_filename(dir, "..", "..", "..", "winpoint.png", NULL);
    const char *prefix = g_getenv("WIN11_INSTALL_PREFIX");
    g_autofree char *default_prefix = g_build_filename(g_get_home_dir(), ".local", NULL);
    session_launcher = g_build_filename(prefix && g_path_is_absolute(prefix) ? prefix : default_prefix,
                                        "bin", "winpoint-hyprland", NULL);
    if (self_test) {
        if (access(backend, R_OK) || access(icon, R_OK)) return 1;
        puts("WinPoint Setup OK");
        return 0;
    }
    line = g_string_new(NULL);
    GtkApplication *app = gtk_application_new("io.github.win11shell.Setup", G_APPLICATION_NON_UNIQUE);
    g_signal_connect(app, "activate", G_CALLBACK(activate), NULL);
    int status = g_application_run(G_APPLICATION(app), 1, argv);
    g_object_unref(app);
    g_string_free(line, TRUE);
    g_free(release);
    g_free(reason);
    g_free(notice);
    g_free(warning);
    g_free(session_launcher);
    g_free(backend);
    g_free(icon);
    return status;
}
