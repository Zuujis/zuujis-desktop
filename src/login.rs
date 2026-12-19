//! Open at login on a Mac: a launch agent in the person's own Library that opens the app.

use std::io;
use std::path::{Path, PathBuf};

pub const LABEL: &str = "com.zuujis.desktop.login";

/// The `.app` folder that holds this program, when it runs from one.
pub fn bundle_of(program: &Path) -> Option<&Path> {
    let bundle = program.parent()?.parent()?.parent()?;
    bundle
        .extension()
        .is_some_and(|extension| extension == "app")
        .then_some(bundle)
}

pub fn agent_file(home: &Path) -> PathBuf {
    home.join("Library/LaunchAgents").join(format!("{LABEL}.plist"))
}

/// The launch agent. `None` when the app's path cannot be written into it.
pub fn agent(bundle: &Path) -> Option<String> {
    let path = bundle.to_str().filter(|path| !path.chars().any(char::is_control))?;
    let path = path.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    Some(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LABEL}</string>
    <key>AssociatedBundleIdentifiers</key>
    <string>com.zuujis.desktop</string>
    <key>ProgramArguments</key>
    <array>
        <string>/usr/bin/open</string>
        <string>{path}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#
    ))
}

/// Turns it on or off. macOS reads the file at the next login.
pub fn set(home: &Path, bundle: &Path, on: bool) -> io::Result<()> {
    let file = agent_file(home);
    if !on {
        return match std::fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    let text = agent(bundle).ok_or_else(|| io::Error::other("the app's path cannot be saved"))?;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(file, text)
}
