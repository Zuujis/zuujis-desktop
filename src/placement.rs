//! Where the window was, so it opens there again. Sizes are in points, not pixels.

use std::path::Path;

use serde_json::{Value, json};

/// The smallest window that is restored.
const SMALLEST: (f64, f64) = (400.0, 300.0);
/// How much of the window's top edge must be on a screen, so it can still be dragged.
const GRAB: (f64, f64) = (100.0, 30.0);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub area: Area,
    pub maximized: bool,
}

impl Placement {
    /// Whether the saved window can be reached on one of these screens. A screen may have been unplugged.
    pub fn fits(&self, screens: &[Area]) -> bool {
        let window = self.area;
        window.width >= SMALLEST.0
            && window.height >= SMALLEST.1
            && screens.iter().any(|screen| {
                let across = (window.x + window.width).min(screen.x + screen.width) - window.x.max(screen.x);
                across >= GRAB.0 && window.y >= screen.y && window.y <= screen.y + screen.height - GRAB.1
            })
    }

    pub fn to_json(self) -> String {
        json!({
            "x": self.area.x,
            "y": self.area.y,
            "width": self.area.width,
            "height": self.area.height,
            "maximized": self.maximized,
        })
        .to_string()
    }

    pub fn from_json(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        let number = |name: &str| value.get(name)?.as_f64().filter(|number| number.is_finite());
        Some(Self {
            area: Area {
                x: number("x")?,
                y: number("y")?,
                width: number("width")?,
                height: number("height")?,
            },
            maximized: value.get("maximized")?.as_bool()?,
        })
    }

    pub fn load(file: &Path) -> Option<Self> {
        Self::from_json(&std::fs::read_to_string(file).ok()?)
    }

    pub fn save(self, file: &Path) -> std::io::Result<()> {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(file, self.to_json())
    }
}
