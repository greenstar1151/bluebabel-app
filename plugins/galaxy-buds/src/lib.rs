//! Galaxy Buds observations and noise mode control over an RFCOMM byte stream.

mod engine;
mod model;
mod wire;

use bluebabel_device_contract::Engine;

pub const MANIFEST: &str = include_str!("../plugin.toml");

/// Creates one engine for a model selected from this plugin's manifest.
pub fn create_engine(model: &str) -> Option<impl Engine + 'static> {
    match model {
        "buds4-pro" => Some(engine::GalaxyBuds::default()),
        _ => None,
    }
}
