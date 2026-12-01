# Device plugins

Each directory here holds one plugin for a protocol family: its `plugin.toml` manifest, its engine crate, its tests and its device evidence. The directory name is the plugin `id`. Cargo treats every directory here as a workspace member, so each one needs a `Cargo.toml`.

Vendor names, model identifiers, protocol constants and captures belong inside the plugin's own directory. Code elsewhere in the repository uses a plugin through the [device contract crate](../crates/device-contract/src/lib.rs). The host's plugin registration is the only place outside this directory that names a plugin crate.

Running `uv run tests/test_manifest.py` from the repository root validates each `plugin.toml` against the [manifest schema](../spec/0.1/manifest.schema.json). It also checks that the manifest `id` matches the directory name and that its `version` matches the crate version.
