use serde::Deserialize;

#[derive(Deserialize)]
pub struct DeviceSnapshot {
    pub name: String,
    pub batteries: Vec<BatteryReading>,
    pub noise_mode: Option<NoiseMode>,
}

#[derive(Deserialize)]
pub struct BatteryReading {
    pub component: String,
    pub percent: Option<u8>,
    pub charging: bool,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum NoiseMode {
    Off,
    NoiseCancelling,
    Ambient,
    Adaptive,
    #[serde(other)]
    Unknown,
}

impl NoiseMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::NoiseCancelling => "Noise cancelling",
            Self::Ambient => "Ambient sound",
            Self::Adaptive => "Adaptive",
            Self::Unknown => "Unrecognized mode",
        }
    }
}

impl DeviceSnapshot {
    pub fn recorded() -> Self {
        serde_json::from_str(include_str!("../fixtures/recorded-headset.json"))
            .expect("the bundled device snapshot must be valid")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_snapshot_contains_expected_readings() {
        let device = DeviceSnapshot::recorded();
        assert_eq!(device.name, "Bluetooth headset");
        assert_eq!(device.batteries.len(), 1);
        let battery = &device.batteries[0];
        assert_eq!(battery.component, "Headset");
        assert_eq!(battery.percent, Some(91));
        assert!(!battery.charging);
        assert_eq!(device.noise_mode, Some(NoiseMode::Off));
    }

    #[test]
    fn missing_readings_and_unrecognized_modes_remain_distinct() {
        let device: DeviceSnapshot = serde_json::from_str(
            r#"{"name":"Earbuds","batteries":[{"component":"Left","percent":null,"charging":false}],"noise_mode":"other"}"#,
        ).unwrap();
        assert_eq!(device.batteries[0].percent, None);
        assert_eq!(device.noise_mode, Some(NoiseMode::Unknown));
        let device: DeviceSnapshot =
            serde_json::from_str(r#"{"name":"Headset","batteries":[]}"#).unwrap();
        assert!(device.noise_mode.is_none());
    }
}
