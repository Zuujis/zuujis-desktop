//! Names for saved files. A download never replaces a file that is already there.

use std::path::{Path, PathBuf};

/// A free path in `folder` for the name a site suggested.
pub fn free_path(folder: &Path, suggested: &Path) -> Option<PathBuf> {
    let name = suggested
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| {
            name.chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .trim_start_matches('.')
                .to_owned()
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "download".to_owned());
    let first = folder.join(&name);
    if !first.exists() {
        return Some(first);
    }
    let name = Path::new(&name);
    let stem = name.file_stem()?.to_str()?;
    let extension = name.extension().and_then(|extension| extension.to_str());
    (1..1000)
        .map(|number| match extension {
            Some(extension) => folder.join(format!("{stem} ({number}).{extension}")),
            None => folder.join(format!("{stem} ({number})")),
        })
        .find(|path| !path.exists())
}
