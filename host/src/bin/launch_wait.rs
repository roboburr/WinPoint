//! Keep the short-lived GIO launcher alive until activation has actually finished.
//!
//! The synchronous AppInfo launch methods may only queue a D-Bus activation. In
//! particular, returning success and exiting immediately can discard the request
//! or its activation error. Let GIO finish its own launch path before the ACK;
//! never add an Exec retry, since an application may already have received it.
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

type Completion = Box<dyn FnOnce(Result<(), glib::Error>)>;
// The host waits twelve seconds for our ACK. Leave room for process startup and
// transport, and do not wait for the application's window or eventual lifetime.
const ACTIVATION_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) fn complete(
    lang: crate::i18n::Lang,
    start: impl FnOnce(&gio::Cancellable, Completion),
) -> Result<(), String> {
    complete_with_timeout(lang, ACTIVATION_TIMEOUT, start)
}

fn complete_with_timeout(
    lang: crate::i18n::Lang,
    timeout: Duration,
    start: impl FnOnce(&gio::Cancellable, Completion),
) -> Result<(), String> {
    use gio::prelude::*;
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            let result = Rc::new(RefCell::new(None));
            let completed = result.clone();
            let cancellable = gio::Cancellable::new();
            let deadline = Instant::now() + timeout;
            start(
                &cancellable,
                Box::new(move |value| *completed.borrow_mut() = Some(value)),
            );
            loop {
                // Only dispatch this launcher's context, not a GUI/default context.
                // A nonblocking iteration also keeps a missing reply time-bounded.
                context.iteration(false);
                if let Some(value) = result.borrow_mut().take() {
                    return value.map_err(|error| error.to_string());
                }
                if Instant::now() >= deadline {
                    // This cancels our pending request, not the application. Do not
                    // retry: a late or lost reply does not prove that no app started.
                    cancellable.cancel();
                    return Err(crate::i18n::tr(lang, "launch.programTimedOut"));
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        })
        .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use gio::prelude::*;

    #[test]
    fn completion_dispatches_its_own_context_before_returning() {
        let outer = glib::MainContext::new();
        outer
            .with_thread_default(|| {
                complete(crate::i18n::Lang::En, |_, done| {
                    let inner = glib::MainContext::ref_thread_default();
                    assert_ne!(inner, outer);
                    inner.spawn_local(async move {
                        done(Ok(()));
                    });
                })
                .unwrap();
                assert_eq!(glib::MainContext::ref_thread_default(), outer);
            })
            .unwrap();
    }

    #[test]
    fn completion_preserves_activation_errors() {
        let error = complete(crate::i18n::Lang::En, |_, done| {
            glib::MainContext::ref_thread_default().spawn_local(async move {
                done(Err(glib::Error::new(
                    gio::IOErrorEnum::Failed,
                    "fixture activation refused",
                )));
            });
        })
        .unwrap_err();
        assert!(error.contains("fixture activation refused"), "{error}");
    }

    #[test]
    fn missing_completion_is_bounded_cancels_only_request_and_never_retries() {
        let mut starts = 0;
        let mut pending = None;
        let started = Instant::now();
        let error = complete_with_timeout(
            crate::i18n::Lang::En,
            Duration::from_millis(20),
            |cancellable, _| {
                starts += 1;
                pending = Some(cancellable.clone());
            },
        )
        .unwrap_err();
        assert_eq!(starts, 1);
        assert!(pending.unwrap().is_cancelled());
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(
            error,
            crate::i18n::tr(crate::i18n::Lang::En, "launch.programTimedOut")
        );
    }
}
