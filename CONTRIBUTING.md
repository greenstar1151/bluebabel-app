# Contributing

## Proposing a contract change

Describe the device behavior that motivates the change and what an independent host and engine should observe. Include a small input sequence, its expected results, and the effect on an existing plugin. Start with the [compatibility rules](spec/0.2/README.md#compatibility) when choosing a target version.

Keep the specification, schema, examples and [conformance cases](spec/0.2/conformance.md) consistent. The schema tests cover the example manifest and rejected inputs. Device selection and session conformance use the behavioral cases linked above. Run the manifest checks from the repository root with `uv run tests/test_manifest.py`. With Python 3.11 or newer and the script's declared `jsonschema` dependency installed, `python3 tests/test_manifest.py` runs the same checks.

## Contributing device evidence

Identify the model, firmware, host platform and how the observation was obtained. For a write, include the requested change and the device's subsequent report. Label synthetic traces and distinguish observed behavior from an inference. If captures are shared, trim them to the exchange under discussion and remove pairing keys, device addresses, serial numbers and personal device names.

A layout or value taken from a public implementation is not device evidence. State that it has not been observed on a device wherever it is documented, and keep write level `none` for the models it covers. Write your own code from the protocol facts rather than copying code, tables or captures from another project.

On macOS and Windows the app can [record a session](README.md#record-a-session) as a trace that replays through the plugin's engine. BlueBabel adds neither the device address nor the device name to a trace, but it keeps the exchanged bytes unchanged, because an edited frame no longer replays. A device can report its address, name or serial number in those bytes, so look for them before sharing the trace.

## Changing a dependency

After changing a dependency or the Rust toolchain in `rust-toolchain.toml`, refresh `packaging/licenses/third-party.json` from the repository root with `python3 scripts/update-licenses.py` and commit the result. The script requires Python 3.11 or newer and Cargo. CI runs `python3 scripts/update-licenses.py --check` to verify that the committed file is up to date.

The script collects license files and full license texts quoted in source comments, and fails if a package has neither. It cannot find third-party code that a package's source only names without quoting the license text. When a license text is missing, copy it from the original project into `packaging/licenses/texts/`, list it in `packaging/licenses/sources.toml` with a `license` expression that covers it if the package's metadata does not, and run the script again. Commit those files along with `packaging/licenses/third-party.json`.
