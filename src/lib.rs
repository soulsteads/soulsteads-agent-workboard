#[rustfmt::skip]
#[allow(dead_code)] // The standalone module also supplies APIs for other products.
#[path = "../web/platform-ui/config_cli.rs"]
mod config_cli;
#[rustfmt::skip]
#[allow(dead_code)] // The standalone module also supplies APIs for other products.
#[path = "../web/platform-ui/config_postgres.rs"]
mod config_postgres;
#[rustfmt::skip]
#[allow(dead_code)] // The standalone module also supplies APIs for other products.
#[path = "../web/platform-ui/config_reviews.rs"]
mod config_reviews;
#[rustfmt::skip]
#[allow(dead_code)] // The standalone module also supplies APIs for other products.
#[path = "../web/platform-ui/config_sqlite.rs"]
mod config_sqlite;
#[rustfmt::skip]
#[allow(dead_code)] // The standalone module also supplies APIs for other products.
#[path = "../web/platform-ui/config_store.rs"]
mod config_store;
#[rustfmt::skip]
#[allow(dead_code)] // The standalone module also supplies APIs for other products.
#[path = "../web/platform-ui/database.rs"]
mod database;
#[rustfmt::skip]
#[allow(dead_code)] // The standalone module also supplies APIs for other products.
#[path = "../web/platform-ui/product_settings.rs"]
mod product_settings;
#[rustfmt::skip]
#[allow(dead_code)] // The standalone module also supplies APIs for other products.
#[path = "../web/platform-ui/strict_json.rs"]
mod strict_json;
pub mod accounts;
#[rustfmt::skip]
#[path = "../vendor/managed-sign-in/managed.rs"]
#[allow(dead_code)] // This product handles its own session and response lifecycle.
mod managed;
pub mod mcp;
pub mod model;
pub mod query;
pub mod schema;
pub mod settings;
pub mod store;
#[cfg(test)]
mod test_support;
pub mod web;
pub mod webhooks;
#[cfg(all(unix, any(test, feature = "workspace-preview")))]
pub mod workspace_preview;

pub use model::*;
pub use store::{Error, Store};
