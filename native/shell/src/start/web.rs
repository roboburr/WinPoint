//! Start's Web tab (Windows 11's web preview, an embedded browser view): DuckDuckGo's results for the query in a
//! small WebKit view (its HTML version, LITE, in Start's light or dark). Only duckduckgo.com is shown in it: a result or any other link the user clicks opens in the
//! default browser and closes Start; what a page loads on its own elsewhere (an iframe, a script) is not followed.
//!
//! Privacy and RAM (Robin: the trade-off may well be worth it, keep it as low as possible): nothing loads before
//! the Web tab shows and typing pauses (Alle and the other tabs never go online); an ephemeral network session
//! (no cookies, cache or history kept); no WebGL, Web Audio, media or GPU; the view and its WebKit processes are
//! made on the first visit of the tab and go 30 s after Start closed. `search.webPreview` false (Settings >
//! Privacy en beveiliging > Zoekmachtigingen), a build without the `web-preview` feature or a page that fails: the
//! Web tab's row, which opens the search in the browser.
// a build without the view uses only the Web tab's row: this logic is left for its tests
#![cfg_attr(not(feature = "web-preview"), allow(dead_code))]
use gtk::glib;

/// How long typing pauses before the view loads the query.
pub const PAUSE_MS: u64 = 400;
/// How long the view stays after Start closed (reopened sooner: no new WebKit processes).
pub const KEEP_SECS: u32 = 30;
/// DuckDuckGo's HTML version, its scripts off (html.duckduckgo.com; Robin's choice, 22-12): its web process ~110 MB PSS
/// against 230-340 MB for the full site (measured, three searches), no ads. It ignores kae and kad: Start's theme
/// comes from STYLE and DARK. False: the full site, in Start's language and theme.
pub const LITE: bool = true;
/// The full site at 90 %: its layout needs about 650 px, the Web tab has about 580.
const ZOOM: f64 = 0.9;
/// The HTML version in the Web tab: without its header (logo, a second search box, region and time in English: the
/// query is typed in Start), its feedback link and ads, and its 100 px left margin (the logo's column); Start's font.
const STYLE: &str = "#header, .site-wrapper-border, .feedback-btn, .result--ad { display: none !important; } \
    body, input, button { font-family: 'Segoe UI Variable Text', 'Segoe UI', Inter, Cantarell, sans-serif !important; } \
    .serp__results { padding: 4px 6px 0 6px !important; max-width: none !important; } \
    .zci-wrapper { padding: 12px 16px !important; } .zci { width: auto !important; }";
/// And in dark Start: the page's colours turned dark.
const DARK: &str = "html, body, .serp__results, .result, .results { background: #1c1c1c !important; color: #dedede !important; } \
    .result__a, .result__a:visited, .zci__result a { color: #8ab4f8 !important; } \
    .result__url, .result__extras__url, .result__extras__url a { color: #7fbf8b !important; } \
    .result__snippet, .result__snippet a { color: #c8c8c8 !important; } .result__snippet b { color: #ffffff !important; } \
    .result.highlight, .result__body.highlight { background: #262626 !important; border-color: #333333 !important; } \
    .zci-wrapper { background: #262626 !important; border-color: #333333 !important; color: #dedede !important; } \
    .zci__heading, .no-results__error-message, .no-results__error-message h1, .no-results { color: #dedede !important; } \
    .btn, .btn--alt, input[type=submit] { background: #2d2d2d !important; color: #dedede !important; border-color: #3d3d3d !important; }";

/// DuckDuckGo's results for `q` in the view: the Dutch region, the UI language, Start's light or dark, no ads.
pub fn results_url(q: &str, en: bool, dark: bool, lite: bool) -> String {
    if lite {
        return format!("https://html.duckduckgo.com/html/?q={}&kl=nl-nl", glib::Uri::escape_string(q, None, false));
    }
    format!(
        "https://duckduckgo.com/?q={}&kl=nl-nl&kad={}&kae={}&k1=-1&ia=web",
        glib::Uri::escape_string(q, None, false),
        if en { "en_US" } else { "nl_NL" },
        if dark { "d" } else { "-1" }
    )
}

/// The host of an https address, lower case; None for any other scheme.
fn https_host(uri: &str) -> Option<String> {
    let parsed = glib::Uri::parse(uri, glib::UriFlags::NONE).ok()?;
    (parsed.scheme().eq_ignore_ascii_case("https")).then(|| parsed.host().map(|h| h.to_ascii_lowercase())).flatten()
}

/// Whether WebKit can start its sandbox here. It runs its processes in bubblewrap, and when bwrap cannot make its
/// namespaces (no unprivileged user namespaces, a container, a sandbox around the session) WebKit ends the whole
/// process with g_error: winp-shell, so the taskbar too. Asked once, before the first view (a few ms).
pub fn sandbox_works() -> bool {
    static WORKS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WORKS.get_or_init(|| {
        // WebKit's own switch: then it starts no sandbox
        std::env::var_os("WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS").is_some()
            || std::process::Command::new("bwrap")
                .args(["--die-with-parent", "--unshare-pid", "--unshare-uts", "--unshare-ipc", "--ro-bind", "/", "/", "true"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
    })
}

fn is_ddg(host: &str) -> bool {
    host == "duckduckgo.com" || host.ends_with(".duckduckgo.com")
}

/// Where a navigation of the view goes: None stays in it (DuckDuckGo itself), Some(address) opens in the browser:
/// any other address, and the one behind DuckDuckGo's redirect (duckduckgo.com/l/?uddg=…).
pub fn leaves(uri: &str) -> Option<String> {
    let Some(host) = https_host(uri) else {
        // about:blank and data: stay (WebKit's own); http and the rest leave
        return (!uri.starts_with("about:") && !uri.starts_with("data:")).then(|| uri.to_owned());
    };
    if !is_ddg(&host) {
        return Some(uri.to_owned());
    }
    let parsed = glib::Uri::parse(uri, glib::UriFlags::NONE).ok()?;
    if parsed.path() != "/l/" && parsed.path() != "/l" {
        return None;
    }
    let query = parsed.query()?;
    query
        .split('&')
        .find_map(|kv| kv.strip_prefix("uddg="))
        .and_then(|v| glib::Uri::unescape_string(v, None::<&str>))
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(feature = "web-preview")]
pub use view::Web;

#[cfg(feature = "web-preview")]
mod view {
    use super::{DARK, KEEP_SECS, LITE, PAUSE_MS, STYLE, ZOOM, leaves, results_url, sandbox_works};
    use crate::core::Shell;
    use gtk::glib;
    use gtk::prelude::*;
    use serde_json::json;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::Duration;
    use webkit6::prelude::*;

    pub struct Web {
        shell: Rc<Shell>,
        /// The Web tab's content: the view, made on its first visit.
        pub holder: gtk::Box,
        view: RefCell<Option<webkit6::WebView>>,
        /// The address the view shows or loads.
        loaded: RefCell<String>,
        /// A load failed (no network): the Web tab shows its row until the next query.
        failed: Cell<bool>,
        pause: RefCell<Option<glib::SourceId>>,
        keep: RefCell<Option<glib::SourceId>>,
        /// Search::update, when the view fails or comes back.
        changed: RefCell<Option<Box<dyn Fn()>>>,
        /// The theme the view's style sheet is for (dark), None before the first.
        styled: Cell<Option<bool>>,
    }

    impl Web {
        pub fn new(shell: &Rc<Shell>) -> Rc<Web> {
            let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
            holder.add_css_class("w11-sr-web");
            holder.set_widget_name("start-web");
            holder.set_hexpand(true);
            holder.set_vexpand(true);
            holder.set_overflow(gtk::Overflow::Hidden);
            Rc::new(Web {
                shell: shell.clone(),
                holder,
                view: RefCell::new(None),
                loaded: RefCell::new(String::new()),
                failed: Cell::new(false),
                pause: RefCell::new(None),
                keep: RefCell::new(None),
                changed: RefCell::new(None),
                styled: Cell::new(None),
            })
        }

        pub fn on_changed(&self, f: impl Fn() + 'static) {
            *self.changed.borrow_mut() = Some(Box::new(f));
        }

        /// Whether the Web tab shows the view (else its row): on in Settings, WebKit's sandbox works, no failed load.
        pub fn shown(&self) -> bool {
            self.shell.setting("search.webPreview") != false && !self.failed.get() && sandbox_works()
        }

        /// The Web tab shows query `q` (trimmed, not empty): load it once typing pauses.
        pub fn show(self: &Rc<Self>, q: &str) {
            if let Some(id) = self.keep.borrow_mut().take() {
                id.remove();
            }
            self.cancel_pause();
            if self.shell.setting("search.webPreview") == false || !sandbox_works() {
                return;
            }
            let url = results_url(q, self.shell.lang() == "en", self.shell.dark(), LITE);
            if *self.loaded.borrow() == url {
                // the same page: only Start's theme may have changed since
                if let Some(view) = self.view.borrow().as_ref() {
                    self.style(view);
                }
                return;
            }
            if self.failed.replace(false) {
                self.notify();
            }
            let weak = Rc::downgrade(self);
            let id = glib::timeout_add_local_once(Duration::from_millis(PAUSE_MS), move || {
                let Some(me) = weak.upgrade() else { return };
                me.pause.borrow_mut().take();
                let view = me.view();
                me.style(&view);
                *me.loaded.borrow_mut() = url.clone();
                view.load_uri(&url);
            });
            *self.pause.borrow_mut() = Some(id);
        }

        /// Another tab or an empty query: nothing more loads (the page stays for a return to the tab).
        pub fn hide(&self) {
            self.cancel_pause();
            if let Some(view) = self.view.borrow().as_ref()
                && view.is_loading()
            {
                view.stop_loading();
                self.loaded.borrow_mut().clear();
            }
        }

        /// Start closed: the view and its WebKit processes go after KEEP_SECS.
        pub fn closed(self: &Rc<Self>) {
            self.hide();
            if self.view.borrow().is_none() || self.keep.borrow().is_some() {
                return;
            }
            let weak = Rc::downgrade(self);
            let id = glib::timeout_add_seconds_local_once(KEEP_SECS, move || {
                if let Some(me) = weak.upgrade() {
                    me.keep.borrow_mut().take();
                    me.drop_view();
                }
            });
            *self.keep.borrow_mut() = Some(id);
        }

        /// The HTML version's look in Start (STYLE, DARK in dark Start); the full site follows kae itself.
        fn style(&self, view: &webkit6::WebView) {
            if !LITE {
                return;
            }
            let Some(content) = view.user_content_manager() else { return };
            let dark = self.shell.dark();
            if self.styled.replace(Some(dark)) == Some(dark) {
                return;
            }
            content.remove_all_style_sheets();
            let css = if dark { format!("{STYLE} {DARK}") } else { STYLE.to_owned() };
            content.add_style_sheet(&webkit6::UserStyleSheet::new(
                &css,
                webkit6::UserContentInjectedFrames::TopFrame,
                webkit6::UserStyleLevel::User,
                &["https://*.duckduckgo.com/*"],
                &[],
            ));
        }

        fn cancel_pause(&self) {
            if let Some(id) = self.pause.borrow_mut().take() {
                id.remove();
            }
        }

        fn notify(&self) {
            if let Some(f) = self.changed.borrow().as_ref() {
                f();
            }
        }

        fn drop_view(&self) {
            let Some(view) = self.view.borrow_mut().take() else { return };
            self.holder.remove(&view);
            view.terminate_web_process();
            self.loaded.borrow_mut().clear();
            self.styled.set(None);
            // the view held the last references to its context and ephemeral session: their processes end
        }

        /// The view, made on first use: its own context and ephemeral session, the lean settings.
        fn view(self: &Rc<Self>) -> webkit6::WebView {
            if let Some(view) = self.view.borrow().as_ref() {
                return view.clone();
            }
            let context = webkit6::WebContext::new();
            context.set_cache_model(webkit6::CacheModel::DocumentViewer);
            let session = webkit6::NetworkSession::new_ephemeral();
            let settings = webkit6::Settings::new();
            settings.set_hardware_acceleration_policy(webkit6::HardwareAccelerationPolicy::Never);
            settings.set_enable_webgl(false);
            settings.set_enable_webaudio(false);
            settings.set_enable_media(false);
            settings.set_media_playback_requires_user_gesture(true);
            settings.set_enable_page_cache(false);
            settings.set_enable_developer_extras(false);
            settings.set_javascript_can_open_windows_automatically(false);
            // the HTML version's scripts stay off; evaluate_javascript (the harness) still runs
            settings.set_enable_javascript_markup(!LITE);
            let view = webkit6::WebView::builder().web_context(&context).network_session(&session).settings(&settings).build();
            view.set_widget_name("start-web-view");
            if !LITE {
                view.set_zoom_level(ZOOM);
            }
            view.set_hexpand(true);
            view.set_vexpand(true);
            // typing stays in Start's box: the view never takes the focus
            view.set_focusable(false);
            view.set_can_focus(false);
            let weak = Rc::downgrade(self);
            view.connect_decide_policy(move |_, decision, kind| {
                let Some(me) = weak.upgrade() else { return false };
                me.decide(decision, kind)
            });
            // a new window (target=_blank, middle click): the browser, never a window of Start
            let weak = Rc::downgrade(self);
            view.connect_create(move |_, action| {
                let uri = action.request().and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
                if let Some(me) = weak.upgrade()
                    && !uri.is_empty()
                {
                    me.open(leaves(&uri).unwrap_or(uri));
                }
                None
            });
            let weak = Rc::downgrade(self);
            view.connect_load_failed(move |_, _, _, error| {
                // a newer query or a link the policy kept out interrupts a load: not a failure
                let interrupted = error.matches(webkit6::NetworkError::Cancelled)
                    || error.matches(webkit6::PolicyError::FrameLoadInterruptedByPolicyChange);
                if let Some(me) = weak.upgrade()
                    && !interrupted
                {
                    me.loaded.borrow_mut().clear();
                    me.failed.set(true);
                    me.notify();
                }
                false
            });
            let weak = Rc::downgrade(self);
            view.connect_web_process_terminated(move |_, reason| {
                if let Some(me) = weak.upgrade()
                    && reason != webkit6::WebProcessTerminationReason::TerminatedByApi
                {
                    me.loaded.borrow_mut().clear();
                    me.failed.set(true);
                    me.notify();
                }
            });
            self.holder.append(&view);
            *self.view.borrow_mut() = Some(view.clone());
            view
        }

        /// decide-policy: DuckDuckGo stays in the view; a link the user follows elsewhere opens in the browser.
        fn decide(self: &Rc<Self>, decision: &webkit6::PolicyDecision, kind: webkit6::PolicyDecisionType) -> bool {
            if !matches!(kind, webkit6::PolicyDecisionType::NavigationAction | webkit6::PolicyDecisionType::NewWindowAction) {
                return false;
            }
            let Some(action) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>().and_then(|d| d.navigation_action()) else {
                return false;
            };
            let user = action.is_user_gesture() || action.navigation_type() == webkit6::NavigationType::LinkClicked;
            let uri = action.request().and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
            let Some(target) = leaves(&uri) else { return false };
            decision.ignore();
            if user || kind == webkit6::PolicyDecisionType::NewWindowAction {
                self.open(target);
            }
            true
        }

        /// The harness (dev.rs "start-web"): `load` an address, run `js` in the page; then the view's state.
        pub fn dev(&self, v: &serde_json::Value) -> serde_json::Value {
            let view = self.view.borrow().clone();
            if let Some(view) = view.as_ref() {
                if let Some(uri) = v["load"].as_str() {
                    *self.loaded.borrow_mut() = uri.to_owned();
                    view.load_uri(uri);
                    if self.failed.replace(false) {
                        self.notify();
                    }
                }
                if let Some(code) = v["js"].as_str() {
                    view.evaluate_javascript(code, None, None, gtk::gio::Cancellable::NONE, |_| {});
                }
            }
            json!({
                "view": view.is_some(),
                "shown": self.shown(),
                "visible": self.holder.is_visible(),
                "failed": self.failed.get(),
                "sandbox": sandbox_works(),
                "uri": view.as_ref().and_then(|w| w.uri()).map(|u| u.to_string()),
                "title": view.as_ref().and_then(|w| w.title()).map(|u| u.to_string()),
                "loading": view.as_ref().is_some_and(|w| w.is_loading()),
                "progress": view.as_ref().map(|w| w.estimated_load_progress()),
            })
        }

        /// A link in the browser, and Start closes (as a result in Windows' web preview).
        fn open(&self, uri: String) {
            self.shell.fire("apps.openUri", json!({"uri": uri}));
            super::super::dismiss();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_asks_duckduckgo_in_the_language_and_theme() {
        assert_eq!(
            results_url("pdf lezen", false, false, false),
            "https://duckduckgo.com/?q=pdf%20lezen&kl=nl-nl&kad=nl_NL&kae=-1&k1=-1&ia=web"
        );
        assert_eq!(results_url("pdf lezen", true, true, true), "https://html.duckduckgo.com/html/?q=pdf%20lezen&kl=nl-nl");
        let en = results_url("a&b=c #1", true, true, false);
        assert!(en.starts_with("https://duckduckgo.com/?q=a%26b%3Dc%20%231&"), "{en}");
        assert!(en.contains("&kad=en_US&kae=d&"), "{en}");
    }

    #[test]
    fn only_duckduckgo_stays_in_the_view() {
        assert_eq!(leaves("https://duckduckgo.com/?q=pdf&ia=web"), None);
        assert_eq!(leaves("https://links.duckduckgo.com/d.js?q=pdf"), None);
        assert_eq!(leaves("about:blank"), None);
        assert_eq!(leaves("https://example.org/a?b=1"), Some("https://example.org/a?b=1".into()));
        assert_eq!(leaves("http://duckduckgo.com/"), Some("http://duckduckgo.com/".into()), "not https: the browser");
        assert_eq!(leaves("https://duckduckgo.com.evil.example/"), Some("https://duckduckgo.com.evil.example/".into()));
        // DuckDuckGo's redirect: the address behind it
        assert_eq!(
            leaves("https://duckduckgo.com/l/?uddg=https%3A%2F%2Fwww.example.org%2Fpdf%3Fx%3D1&rut=abc"),
            Some("https://www.example.org/pdf?x=1".into())
        );
    }
}
