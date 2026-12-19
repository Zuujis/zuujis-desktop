//! The Weather widget can only use the location once the app has been allowed to, and macOS asks only
//! for the app's own process. `robius-location` (MIT) makes the system calls, so this crate has no
//! unsafe code. The coordinates are not used here: the widget reads the location itself.

pub const MENU_ID: &str = "widget-location";

#[cfg(target_os = "macos")]
pub use mac::ask;

#[cfg(not(target_os = "macos"))]
pub fn ask() -> Result<(), std::convert::Infallible> {
    Ok(())
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;

    use robius_location::{Access, Accuracy, Error, Handler, Location, Manager, Result};

    const LOCATION_SETTINGS: &str =
        "x-apple.systempreferences:com.apple.preference.security?Privacy_LocationServices";

    thread_local! {
        // Kept for as long as the app runs: the question goes away if its manager does.
        static MANAGER: RefCell<Option<Manager>> = const { RefCell::new(None) };
    }

    struct Answer;

    impl Handler for Answer {
        fn handle(&self, _location: Location<'_>) {}

        fn error(&self, error: Error) {
            eprintln!("no location: {error:?}");
            // Refused earlier: macOS does not ask twice, so show where to change it.
            if matches!(error, Error::AuthorizationDenied)
                && let Err(error) = open::that_detached(LOCATION_SETTINGS)
            {
                eprintln!("could not open the location settings: {error}");
            }
        }
    }

    /// Asks macOS to let the app use the location. Call it on the main thread, as menu events are.
    pub fn ask() -> Result<()> {
        MANAGER.with_borrow_mut(|slot| {
            let manager = match slot {
                Some(manager) => manager,
                None => slot.insert(Manager::new(Answer)?),
            };
            manager.request_authorization(Access::Foreground, Accuracy::Approximate)?;
            manager.update_once()
        })
    }
}
