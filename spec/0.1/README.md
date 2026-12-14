# Device plugin specification 0.1

Development specification, selected by `format = "0.1"`. Superseded by [0.2](../0.2/README.md).

A host uses this contract to select a protocol-family plugin for a paired Bluetooth audio device and run one engine for each connection. A plugin supplies model profiles, understands the device's wire protocol, and reports identity, battery and noise control state. Version 0.1 defines one RFCOMM byte stream per connection. A host can implement the interface in any language.

The [manifest schema](manifest.schema.json) defines the structure of the parsed TOML. The selection rules below and the [session contract](session.md) define observable behavior. A conforming implementation must satisfy both. The [conformance cases](conformance.md) illustrate how to check them. In these documents, “must” describes a requirement and “may” describes a choice.

## Compatibility

The format selector versions the manifest and session semantics together. A host must support the exact string in the manifest before it can register that plugin. A host supporting several formats selects the one requested. An unsupported format makes the plugin ineligible, even if its fields look familiar.

The plugin's `version` identifies a release of that plugin. It has no role in format negotiation or device selection. Corrections to the 0.1 documents may clarify behavior while preserving the accepted manifests and their observable results. A change to either requires a new format selector and a separate specification directory. This also applies to additional manifest keys because 0.1 readers reject unknown keys.

A native application can link trusted engines at build time. Each registration pairs a manifest with the engine factory built for that plugin release. The factory receives the selected model ID and produces a fresh engine. Native code runs with the host process's permissions. This contract specifies the calls and values across that boundary. Package discovery, binary calling conventions and installation are outside its scope.

## Manifest

A plugin supplies one UTF-8 `plugin.toml` using [TOML 1.0](https://toml.io/en/v1.0.0). The [example](examples/plugin.toml) shows a family profile and a more specific model on the same service. The identifiers in that file are illustrative.

| Field | Meaning |
| --- | --- |
| `format` | Required string, exactly `"0.1"`. |
| `id` | Stable plugin identifier, unique in a host registry. |
| `version` | Plugin release string following [Semantic Versioning 2.0](https://semver.org/spec/v2.0.0.html). |
| `[[model]]` | One or more profiles. Each requires `id` and `service_uuid`. |
| `model.id` | Stable identifier within this plugin. The selected ID is passed to the engine. |
| `model.service_uuid` | RFCOMM service UUID in lowercase, 128-bit, hyphenated form. The host resolves the channel from the device's service record at connection time. |
| `model.pnp` | Optional table. If present, all of `source` (`"usb"` or `"bluetooth"`), `vendor` and `product` (integers 0–65535) are required. Source identifies the authority that issued the vendor ID. |

Plugin and model IDs are 1–64 ASCII characters, start with a lowercase letter, and consist of lowercase letters and digits separated into segments by single hyphens.

Unknown fields, duplicate model IDs and repeated selectors within a manifest invalidate the entire manifest. A selector consists of the service UUID and, when present, the full PnP tuple. A profile for a service in the Bluetooth base UUID space (`xxxxxxxx-0000-1000-8000-00805f9b34fb`) must include a PnP tuple because unrelated devices can advertise the same assigned service.

The schema checks field structure and the PnP requirement for assigned services. A TOML reader must preserve integer types for `vendor` and `product` (for example, `1.0` is a float). Registration must also check uniqueness across profiles.

## Registration and selection

1. Parse the manifest, check the format selector, then validate its structure and semantic rules. Exclude an invalid or unsupported manifest before invoking an engine. For valid manifests that claim the same plugin ID, exclude all registrations for that ID. Registration requires an engine factory bound to that ID.
2. Compare each model against the device's advertised RFCOMM services. Compare UUIDs by their 128-bit value. Every predicate in a profile must match. Missing discovery facts cannot satisfy a predicate. If further discovery supplies facts, the host may repeat selection before opening a session.
3. Rank a matching service plus exact PnP tuple above a matching service alone. Take the unique highest-ranked profile across all eligible plugins. An empty set yields `no_match`. A tie yields `ambiguous` and the host must leave the device unclaimed. Registration order, display names and plugin versions have no weight.
4. Resolve the selected service to one usable RFCOMM channel. If it cannot be resolved uniquely, or the host cannot open the transport, report an open failure and leave the engine unstarted. Create the engine only after a successful open. On reconnect, resolve the endpoint again.

A match selects the protocol to speak. The engine must discover which features the connected device supports before offering writes.
