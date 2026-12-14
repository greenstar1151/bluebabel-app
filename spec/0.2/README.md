# Device plugin specification 0.2

Development specification, selected by `format = "0.2"`.

A host uses this contract to select a protocol-family plugin for a paired Bluetooth audio device and run one engine for each connection. A plugin supplies model profiles, understands the device's wire protocol, and reports identity, battery, placement and noise control state. Version 0.2 defines one RFCOMM byte stream per connection. A host can implement the interface in any language.

The [manifest schema](manifest.schema.json) defines the structure of the parsed TOML. The selection rules below and the [session contract](session.md) define observable behavior. A conforming implementation must satisfy both. The [conformance cases](conformance.md) illustrate how to check them. In these documents, “must” describes a requirement and “may” describes a choice.

## Compatibility

The format selector versions the manifest and session semantics together. A host must support the exact string in the manifest before it can register that plugin. A host supporting several formats selects the one requested. An unsupported format makes the plugin ineligible, even if its fields look familiar.

The plugin's `version` identifies a release of that plugin. It has no role in format negotiation or device selection. Corrections to the 0.2 documents may clarify behavior while preserving the accepted manifests and their observable results. A change to either requires a new format selector and a separate specification directory. This also applies to additional manifest keys because 0.2 readers reject unknown keys.

A native application can link trusted engines at build time. Each registration pairs a manifest with the engine factory built for that plugin release. The factory receives the selected model ID and produces a fresh engine. Native code runs with the host process's permissions. This contract specifies the calls and values across that boundary. Package discovery, binary calling conventions and installation are outside its scope.

### Changes from 0.1

A valid 0.1 manifest is a valid 0.2 manifest once its `format` value is changed, and its profiles select the same devices from a completed service query. The engine must be updated, because the session values differ:

- A PnP predicate may name a vendor without a product. Selection ranks three levels of specificity where 0.1 ranked two.
- Selection distinguishes a service query completed for the connection attempt from records the platform retained, and limits which profiles retained records can select.
- A noise option reports a `write` level (`none`, `experimental` or `verified`) where 0.1 reported a boolean `selectable`.
- `End` carries a reason, and the host bounds the handshake with a ready deadline that closes the generation as `ready_timeout`.
- A `placement` section reports where each component of the device is.
- A noise option can carry a `restriction`, a condition the device sets on changing to it. The host accepts no request for a restricted option.

## Manifest

A plugin supplies one UTF-8 `plugin.toml` using [TOML 1.0](https://toml.io/en/v1.0.0). The [example](examples/plugin.toml) shows three profiles on the same service: one for the whole family, one for a vendor's products, and one for a single model. The identifiers in that file are illustrative.

| Field | Meaning |
| --- | --- |
| `format` | Required string, exactly `"0.2"`. |
| `id` | Stable plugin identifier, unique in a host registry. |
| `version` | Plugin release string following [Semantic Versioning 2.0](https://semver.org/spec/v2.0.0.html). |
| `[[model]]` | One or more profiles. Each requires `id` and `service_uuid`. |
| `model.id` | Stable identifier within this plugin. The selected ID is passed to the engine. |
| `model.service_uuid` | RFCOMM service UUID in lowercase, 128-bit, hyphenated form. The host resolves the channel from the device's service record at connection time. |
| `model.pnp` | Optional table. If present, `source` (`"usb"` or `"bluetooth"`) and `vendor` (integer 0–65535) are required. Source identifies the authority that issued the vendor ID. `product` (integer 0–65535) is optional. Without it the predicate matches every product of that vendor. |

Plugin and model IDs are 1–64 ASCII characters, start with a lowercase letter, and consist of lowercase letters and digits separated into segments by single hyphens.

Unknown fields, duplicate model IDs and repeated selectors within a manifest invalidate the entire manifest. A selector consists of the service UUID and, when present, the PnP predicate. A profile for a service in the Bluetooth base UUID space (`xxxxxxxx-0000-1000-8000-00805f9b34fb`) must include a PnP predicate with a product because unrelated devices, including others from the same vendor, can advertise the same assigned service.

The schema checks field structure and the PnP requirement for assigned services. A TOML reader must preserve integer types for `vendor` and `product` (for example, `1.0` is a float). Registration must also check uniqueness across profiles.

### How much a profile claims

A profile with a product identifies one model. A profile with only a vendor, or with the service alone, claims every device that offers the service, including models the plugin's author has never examined. Such a profile establishes which protocol to speak. It does not establish that the model accepts the same commands. The engine states what it can do for the selected model through the [write level](session.md#published-state) of each option it reports.

## Registration and selection

1. Parse the manifest, check the format selector, then validate its structure and semantic rules. Exclude an invalid or unsupported manifest before invoking an engine. For valid manifests that claim the same plugin ID, exclude all registrations for that ID. Registration requires an engine factory bound to that ID.
2. Gather the device's discovery facts: its advertised RFCOMM services and its PnP ID when it publishes one. Facts are fresh when they come from a service query completed for this connection attempt. Facts are retained when the platform supplies records it kept from an earlier query. A host may use retained facts only when a fresh query does not complete.
3. Compare each model against the facts. Compare UUIDs by their 128-bit value. Every predicate in a profile must match. Missing facts cannot satisfy a predicate. Retained records are weaker evidence than a completed query, so against retained facts a profile without a PnP predicate is ineligible. If further discovery supplies facts, the host may repeat selection before opening a session.
4. Rank each matching profile by its predicates: service with vendor and product, above service with vendor, above service alone. Take the unique highest-ranked profile across all eligible plugins. An empty set yields `no_match`. A tie yields `ambiguous` and the host must leave the device unclaimed. Registration order, display names and plugin versions have no weight. When retained facts select no profile, the host reports that discovery did not complete, because a completed query could still select one.
5. Resolve the selected service to one usable RFCOMM channel. If it cannot be resolved uniquely, or the host cannot open the transport, report an open failure and leave the engine unstarted. Create the engine only after a successful open. On reconnect, gather facts and resolve the endpoint again.

A match selects the protocol to speak. The engine must discover which features the connected device supports before offering writes.
