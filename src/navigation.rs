//! Which addresses may load inside the app's windows.
//!
//! The web view asks about frames as well as whole pages and does not say which it is. The sites'
//! own `frame-src` rules decide what may be framed, before this is asked.

use url::Url;

/// The hub, which the app opens.
pub const HOME: &str = "https://zuujis.com/";

const DOMAIN: &str = "zuujis.com";

/// The human check on the registration form, shown in a frame.
const CHALLENGE_HOST: &str = "challenges.cloudflare.com";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Load it in the app.
    Stay,
    /// Hand it to the normal browser.
    Browser,
    /// Do nothing with it.
    Block,
}

/// Decides where an address goes. Anything not named here is blocked.
pub fn decide(url: &Url) -> Decision {
    match url.scheme() {
        "https" if is_ours(url) || is_challenge(url) => Decision::Stay,
        "https" | "http" | "mailto" => Decision::Browser,
        "about" if matches!(url.path(), "blank" | "srcdoc") => Decision::Stay,
        // A blob carries the address of the page that made it.
        "blob" => match Url::parse(url.path()) {
            Ok(inner) if inner.scheme() == "https" && is_ours(&inner) => Decision::Stay,
            _ => Decision::Block,
        },
        _ => Decision::Block,
    }
}

fn is_plain(url: &Url) -> bool {
    url.username().is_empty() && url.password().is_none() && url.port().is_none()
}

fn is_ours(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let under_domain = host
        .strip_suffix(DOMAIN)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
    under_domain && !matches!(host, "host.zuujis.com" | "wow.zuujis.com") && is_plain(url)
}

fn is_challenge(url: &Url) -> bool {
    url.host_str() == Some(CHALLENGE_HOST) && is_plain(url)
}
