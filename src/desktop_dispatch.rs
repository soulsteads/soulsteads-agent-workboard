//! Ordinary headless CLI: resolve the same local listener without spawning a GUI.
use serde_json::Value;
use std::path::Path;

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
