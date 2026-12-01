//! Registration and selection for native device plugins using format 0.1.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use bluebabel_device_contract::Engine;
use regex::Regex;
use serde::{Deserialize, Deserializer, de};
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

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Pnp {
    pub source: PnpSource,
    pub vendor: u16,
    pub product: u16,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq)]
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
    model_id: &'a str,
    service_uuid: Uuid,
    create_engine: EngineFactory,
}

impl<'a> MatchedPlugin<'a> {
    pub fn plugin_id(&self) -> &'a str {
        self.plugin_id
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
}

impl Registry {
    /// Registers supported manifests and excludes all plugins sharing a duplicate valid ID.
    pub fn new(registrations: &[Registration]) -> Self {
        let mut candidates = HashMap::new();
        for registration in registrations {
            let Ok(manifest) = toml::from_str::<Manifest>(registration.manifest) else {
                continue;
            };
            if !manifest.is_valid() {
                continue;
            }
            candidates
                .entry(manifest.id)
                .and_modify(|candidate| *candidate = None)
                .or_insert_with(|| {
                    Some(RegisteredPlugin {
                        models: manifest.models,
                        create_engine: registration.create_engine,
                    })
                });
        }
        let plugins = candidates
            .into_iter()
            .filter_map(|(id, plugin)| plugin.map(|plugin| (id, plugin)))
            .collect();
        Self { plugins }
    }

    /// Selects the unique most specific match using the device's advertised services and PnP ID.
    pub fn select(&self, device: &DiscoveredDevice) -> Selection<'_> {
        let mut selection = Selection::NoMatch;
        let mut best_rank = None;
        for (plugin_id, plugin) in &self.plugins {
            for model in &plugin.models {
                if !device.services.contains(&model.service_uuid)
                    || model.pnp.is_some_and(|pnp| device.pnp != Some(pnp))
                {
                    continue;
                }
                let rank = u8::from(model.pnp.is_some());
                if best_rank.is_none_or(|best| rank > best) {
                    best_rank = Some(rank);
                    selection = Selection::Matched(MatchedPlugin {
                        plugin_id,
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
    models: Vec<Model>,
    create_engine: EngineFactory,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    id: String,
    version: String,
    #[serde(rename = "model")]
    models: Vec<Model>,
}

impl Manifest {
    fn is_valid(&self) -> bool {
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
        if self.format != "0.1"
            || !valid_id(&self.id)
            || !VERSION.is_match(&self.version)
            || self.models.is_empty()
        {
            return false;
        }

        let mut model_ids = HashSet::new();
        let mut selectors = HashSet::new();
        self.models.iter().all(|model| {
            valid_id(&model.id)
                && model_ids.insert(&model.id)
                && selectors.insert((model.service_uuid, model.pnp))
                && (model.pnp.is_some()
                    || model.service_uuid.as_bytes()[4..] != BLUETOOTH_BASE_UUID.as_bytes()[4..])
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Model {
    id: String,
    #[serde(deserialize_with = "manifest_uuid")]
    service_uuid: Uuid,
    pnp: Option<Pnp>,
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
