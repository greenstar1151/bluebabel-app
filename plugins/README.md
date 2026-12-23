# Device plugins

Each directory here holds one plugin for a protocol family: its `plugin.toml` manifest, its engine crate, its tests and its device evidence. The directory name is the plugin `id`. Cargo treats every directory here as a workspace member, so each one needs a `Cargo.toml`.

A family profile (one that matches a service and vendor, or a service alone, without a product ID) establishes which protocol to speak, not that every matched model accepts the same commands. For models without device evidence, the plugin reads state and reports write level `none`; see [How much a profile claims](../spec/0.2/README.md#how-much-a-profile-claims).

Vendor names, model identifiers, protocol constants and captures belong inside the plugin's own directory. The host uses each engine through the [device contract crate](../crates/device-contract/src/lib.rs). To ship a plugin with the desktop app, add it as a path dependency in the [app manifest](../Cargo.toml) and pair its embedded manifest with its engine factory in the [built-in plugin list](../src/builtins.rs).

Running `uv run tests/test_manifest.py` from the repository root validates each `plugin.toml` against the [manifest schema](../spec/0.2/manifest.schema.json). It also checks that the manifest `id` matches the directory name and that its `version` matches the crate version.

At startup the desktop app writes rejected registrations to standard error. An invalid manifest is identified by its one-based position in the built-in plugin list. If multiple valid manifests claim the same plugin ID, the registry reports that ID once and excludes all of them.
