//! The AppKit frontmost-app source. macOS only, like the API itself.

use objc2::rc::Retained;
use objc2_app_kit::{NSRunningApplication, NSWorkspace};

use crate::tracker::{FrontmostApp, FrontmostSource};

/// Reads `NSWorkspace.sharedWorkspace().frontmostApplication` on each poll.
/// NSWorkspace is documented thread-safe, so the polling thread reads it
/// directly instead of hopping to the main thread. The bundle identifier and
/// name fall back exactly as the Swift engine does.
pub struct WorkspaceFrontmostSource;

impl FrontmostSource for WorkspaceFrontmostSource {
    fn frontmost(&self) -> Option<FrontmostApp> {
        let workspace = NSWorkspace::sharedWorkspace();
        let application: Retained<NSRunningApplication> = workspace.frontmostApplication()?;
        let bundle_id = application
            .bundleIdentifier()
            .map(|name| name.to_string())
            .or_else(|| application.localizedName().map(|name| name.to_string()))
            .unwrap_or_else(|| "unknown".to_owned());
        let app_name = application
            .localizedName()
            .map(|name| name.to_string())
            .unwrap_or_else(|| "Unknown App".to_owned());
        Some(FrontmostApp {
            bundle_id,
            app_name,
        })
    }
}
