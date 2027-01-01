//! Substituted only within the explicitly staged Linux GUI build.
use serde_json::Value;
use std::path::Path;

pub(super) const HELP_FOOTER: &str = "Desktop mode: integrated";

pub(super) fn launch(port: u16, setup: Option<&Path>) -> Result<(), Value> {
    soulsteads_platform_desktop_preview::run_product_app("workboard", Some(port), setup).map_err(
        |_| super::invalid("Could not open native Workboard. Check your Linux graphical session and running Workboard service."),
    )
}
