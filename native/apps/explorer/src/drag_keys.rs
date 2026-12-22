//! The Ctrl and Shift held during a drag of Explorer's, for a drop target in another window that cannot see them.
//! Hyprland passes neither to that target and does not select the drop's action by them (the desktop's
//! drag_files::drop_keys), while the keyboard focus stays with Explorer during the drag. So a drag carries
//! [`KEYS_MIME`] as well: it answers only when the target asks for it at the drop, with the keys held at that moment.
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib};
use std::future::Future;
use std::pin::Pin;

pub const KEYS_MIME: &str = "application/x-win11shell-keys";

/// `{"ctrl":true,"shift":false}`: the desktop's drag_files::reported_keys reads it.
pub fn payload(ctrl: bool, shift: bool) -> String {
    format!("{{\"ctrl\":{ctrl},\"shift\":{shift}}}")
}

fn held() -> (bool, bool) {
    let m = gdk::Display::default()
        .and_then(|d| d.default_seat())
        .and_then(|s| s.keyboard())
        .map(|k| k.modifier_state())
        .unwrap_or_else(gdk::ModifierType::empty);
    (
        m.contains(gdk::ModifierType::CONTROL_MASK),
        m.contains(gdk::ModifierType::SHIFT_MASK),
    )
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct KeysProvider;

    #[glib::object_subclass]
    impl ObjectSubclass for KeysProvider {
        const NAME: &'static str = "WinpExplorerDragKeys";
        type Type = super::KeysProvider;
        type ParentType = gdk::ContentProvider;
    }

    impl ObjectImpl for KeysProvider {}

    impl ContentProviderImpl for KeysProvider {
        fn formats(&self) -> gdk::ContentFormats {
            gdk::ContentFormats::new(&[KEYS_MIME])
        }

        fn write_mime_type_future(
            &self,
            mime_type: &str,
            stream: &gio::OutputStream,
            io_priority: glib::Priority,
        ) -> Pin<Box<dyn Future<Output = Result<(), glib::Error>> + 'static>> {
            // The keys of this moment, not of the drag's start.
            let answer = (mime_type == KEYS_MIME).then(|| {
                let (ctrl, shift) = held();
                payload(ctrl, shift)
            });
            let stream = stream.clone();
            Box::pin(async move {
                let Some(answer) = answer else {
                    return Err(glib::Error::new(
                        gio::IOErrorEnum::NotSupported,
                        "not a drag-keys request",
                    ));
                };
                match stream
                    .write_all_future(answer.into_bytes(), io_priority)
                    .await
                {
                    Ok((_, _, None)) => Ok(()),
                    Ok((_, _, Some(e))) | Err((_, e)) => Err(e),
                }
            })
        }
    }
}

glib::wrapper! {
    pub struct KeysProvider(ObjectSubclass<imp::KeysProvider>) @extends gdk::ContentProvider;
}

/// The drag's part that reports the keys when asked.
pub fn provider() -> gdk::ContentProvider {
    glib::Object::new::<KeysProvider>().upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_keys_payload_is_the_json_the_desktop_reads() {
        assert_eq!(payload(true, false), r#"{"ctrl":true,"shift":false}"#);
        assert_eq!(payload(false, true), r#"{"ctrl":false,"shift":true}"#);
    }
}
