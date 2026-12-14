//! Registration and selection for native device plugins using format 0.2.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use bluebabel_device_contract::Engine;
use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize, de};
use uuid::Uuid;

type EngineFactory = fn(&str) -> Option<Box<dyn Engine>>;

/// An embedded manifest paired with the engine factory for that plugin release.
pub struct Registration {
    pub manifest: &'static str,
    pub create_engine: EngineFactory,
}

/// Device facts obtained from Bluetooth discovery before opening a connection.
#[derive(Debug, Deserialize)]
pub struct DiscoveredDevice {
    #[serde(default)]
    pub services: Vec<Uuid>,
    pub pnp: Option<Pnp>,
}

/// The PnP ID a device publishes in its Device ID service record.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pnp {
    pub source: PnpSource,
    pub vendor: u16,
    pub product: u16,
}

/// A profile's PnP predicate. Without a product it matches every product of the vendor.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq)]
#[serde(deny_unknown_fields)]
struct PnpPredicate {
    source: PnpSource,
    vendor: u16,
    product: Option<u16>,
}

impl PnpPredicate {
    fn matches(self, pnp: Pnp) -> bool {
        self.source == pnp.source
            && self.vendor == pnp.vendor
            && self.product.is_none_or(|product| product == pnp.product)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PnpSource {
    Usb,
    Bluetooth,
}

#[derive(Debug)]
pub enum Selection<'a> {
    NoMatch,
    Ambiguous,
    Matched(MatchedPlugin<'a>),
}

/// A unique matching profile and its factory for the selected model.
#[derive(Debug)]
pub struct MatchedPlugin<'a> {
    plugin_id: &'a str,
    plugin_version: &'a str,
    model_id: &'a str,
    service_uuid: Uuid,
    create_engine: EngineFactory,
}

impl<'a> MatchedPlugin<'a> {
    pub fn plugin_id(&self) -> &'a str {
        self.plugin_id
    }

    pub fn plugin_version(&self) -> &'a str {
        self.plugin_version
    }

    pub fn model_id(&self) -> &'a str {
        self.model_id
    }

    pub fn service_uuid(&self) -> Uuid {
        self.service_uuid
    }

    /// Creates a fresh engine after the host opens the selected RFCOMM service.
    pub fn create_engine(&self) -> Option<Box<dyn Engine>> {
        (self.create_engine)(self.model_id)
    }
}

pub struct Registry {
    plugins: HashMap<String, RegisteredPlugin>,
    diagnostics: Vec<String>,
}

impl Registry {
    /// Registers supported manifests and excludes all plugins sharing a duplicate valid ID.
    pub fn new(registrations: &[Registration]) -> Self {
        let mut plugins = HashMap::new();
        let mut claimed_ids = HashSet::new();
        let mut diagnostics = Vec::new();
        for (index, registration) in registrations.iter().enumerate() {
            let manifest = match Manifest::parse(registration.manifest) {
                Ok(manifest) => manifest,
                Err(error) => {
                    diagnostics.push(format!(
                        "Skipping plugin registration #{}: {error}",
                        index + 1
                    ));
                    continue;
                }
            };
            if !claimed_ids.insert(manifest.id.clone()) {
                if plugins.remove(&manifest.id).is_some() {
                    diagnostics.push(format!(
                        "Duplicate plugin ID {:?}: all registrations for this ID are excluded",
                        manifest.id
                    ));
                }
                continue;
            }
            plugins.insert(
                manifest.id,
                RegisteredPlugin {
                    version: manifest.version,
                    models: manifest.models,
                    create_engine: registration.create_engine,
                },
            );
        }
        Self {
            plugins,
            diagnostics,
        }
    }

    /// Rejected manifests are identified by their one-based position in the registration list.
    /// A duplicate valid ID produces one message covering all registrations with that ID.
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }

    /// Selects the unique most specific match from facts a completed service query supplied.
    pub fn select(&self, device: &DiscoveredDevice) -> Selection<'_> {
        self.select_profile(device, false)
    }

    /// Selects from service records the platform retained from an earlier query.
    /// Only profiles with a PnP predicate are eligible.
    pub fn select_retained(&self, device: &DiscoveredDevice) -> Selection<'_> {
        self.select_profile(device, true)
    }

    /// Creates an engine for a model a registered plugin declares, without selection.
    /// Replaying a recorded session starts from the model ID the recording names.
    pub fn create_engine(&self, plugin_id: &str, model_id: &str) -> Option<Box<dyn Engine>> {
        let plugin = self.plugins.get(plugin_id)?;
        plugin
            .models
            .iter()
            .any(|model| model.id == model_id)
            .then(|| (plugin.create_engine)(model_id))
            .flatten()
    }

    fn select_profile(&self, device: &DiscoveredDevice, require_pnp: bool) -> Selection<'_> {
        let mut selection = Selection::NoMatch;
        let mut best_rank = None;
        for (plugin_id, plugin) in &self.plugins {
            for model in &plugin.models {
                if (require_pnp && model.pnp.is_none())
                    || !device.services.contains(&model.service_uuid)
                    || model
                        .pnp
                        .is_some_and(|pnp| !device.pnp.is_some_and(|fact| pnp.matches(fact)))
                {
                    continue;
                }
                // Service alone, service with vendor, service with vendor and product.
                let rank = model
                    .pnp
                    .map_or(0, |pnp| 1 + u8::from(pnp.product.is_some()));
                if best_rank.is_none_or(|best| rank > best) {
                    best_rank = Some(rank);
                    selection = Selection::Matched(MatchedPlugin {
                        plugin_id,
                        plugin_version: &plugin.version,
                        model_id: &model.id,
                        service_uuid: model.service_uuid,
                        create_engine: plugin.create_engine,
                    });
                } else if best_rank == Some(rank) {
                    selection = Selection::Ambiguous;
                }
            }
        }
        selection
    }
}

struct RegisteredPlugin {
    version: String,
    models: Vec<Model>,
    create_engine: EngineFactory,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    #[serde(rename = "format")]
    _format: String,
    id: String,
    version: String,
    #[serde(rename = "model")]
    models: Vec<Model>,
}

impl Manifest {
    fn parse(text: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Header {
            format: String,
        }
        let header: Header = toml::from_str(text).map_err(|e| e.to_string())?;
        if header.format != "0.2" {
            return Err(format!(
                "unsupported manifest format {:?} (expected 0.2)",
                header.format
            ));
        }
        let manifest: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        manifest
            .validate()
            .map_err(|reason| format!("plugin {:?}: {reason}", manifest.id))?;
        Ok(manifest)
    }

    fn validate(&self) -> Result<(), String> {
        static ID: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\A[a-z][a-z0-9]*(?:-[a-z0-9]+)*\z").unwrap());
        static VERSION: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"\A(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}",
                r"(?:-(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][A-Za-z0-9-]*)",
                r"(?:\.(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][A-Za-z0-9-]*))*)?",
                r"(?:\+[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*)?\z",
            ))
            .unwrap()
        });
        const BLUETOOTH_BASE_UUID: Uuid =
            Uuid::from_u128(0x0000_0000_0000_1000_8000_0080_5f9b_34fb);

        let valid_id = |id: &str| id.len() <= 64 && ID.is_match(id);
        if !valid_id(&self.id) {
            return Err("invalid plugin ID".into());
        }
        if !VERSION.is_match(&self.version) {
            return Err(format!("invalid semantic version {:?}", self.version));
        }
        if self.models.is_empty() {
            return Err("expected at least one model".into());
        }

        let mut model_ids = HashSet::new();
        let mut selectors = HashSet::new();
        for model in &self.models {
            if !valid_id(&model.id) {
                return Err(format!("invalid model ID {:?}", model.id));
            }
            if !model_ids.insert(&model.id) {
                return Err(format!("duplicate model ID {:?}", model.id));
            }
            if !selectors.insert((model.service_uuid, model.pnp)) {
                return Err(format!("model {:?} repeats a selector", model.id));
            }
            if model.pnp.and_then(|pnp| pnp.product).is_none()
                && model.service_uuid.as_bytes()[4..] == BLUETOOTH_BASE_UUID.as_bytes()[4..]
            {
                return Err(format!(
                    "model {:?} requires a PnP product for its Bluetooth base UUID",
                    model.id
                ));
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Model {
    id: String,
    #[serde(deserialize_with = "manifest_uuid")]
    service_uuid: Uuid,
    pnp: Option<PnpPredicate>,
}

fn manifest_uuid<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Uuid, D::Error> {
    let text = String::deserialize(deserializer)?;
    let uuid = Uuid::parse_str(&text).map_err(de::Error::custom)?;
    if uuid.hyphenated().to_string() != text {
        return Err(de::Error::custom("expected a lowercase hyphenated UUID"));
    }
    Ok(uuid)
}

#[cfg(test)]
mod tests;
