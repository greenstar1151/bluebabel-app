//! Sony MDR V2 over an RFCOMM byte stream.

mod engine;
mod mdr;
mod tandem;

pub use engine::SonyMdrV2;

pub const MANIFEST: &str = include_str!("../plugin.toml");

/// Creates one engine for a model selected from this plugin's manifest.
///
/// ```
/// use bluebabel_device_contract::{Effect, Engine, Input};
/// use bluebabel_sony_mdr_v2::create_engine;
///
/// let mut engine = create_engine("wh-1000xm6").unwrap();
/// let opening = engine.step(Input::Opened);
/// assert!(opening.iter().any(|effect| matches!(effect, Effect::Send(_))));
/// assert!(create_engine("unknown-model").is_none());
/// ```
pub fn create_engine(model: &str) -> Option<SonyMdrV2> {
    match model {
        "wh-1000xm6" => Some(SonyMdrV2::new()),
        _ => None,
    }
}
