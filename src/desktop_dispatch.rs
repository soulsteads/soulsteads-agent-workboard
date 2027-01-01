//! Ordinary headless CLI: resolve the same local listener without spawning a GUI.
#[cfg(target_os = "linux")]
use serde_json::Value;
#[cfg(target_os = "linux")]
use std::path::Path;

#[cfg(target_os = "linux")]
pub(super) const HELP_FOOTER: &str = "Desktop mode: headless";
#[cfg(not(target_os = "linux"))]
pub(super) const HELP_FOOTER: &str = "Desktop mode: unsupported";

#[cfg(target_os = "linux")]
pub(super) fn launch(port: u16, setup: Option<&Path>) -> Result<(), Value> {
    println!("Open http://127.0.0.1:{port}/ in your browser.");
    if let Some(path) = setup {
        println!(
            "Open the private owner setup launcher locally: {}",
            path.display()
        );
    }
    Ok(())
}
