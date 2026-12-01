# Contributing

## Proposing a contract change

Describe the device behavior that motivates the change and what an independent host and engine should observe. Include a small input sequence, its expected results, and the effect on an existing plugin. Start with the [compatibility rules](spec/0.1/README.md#compatibility) when choosing a target version.

Keep the specification, schema, examples and [conformance cases](spec/0.1/conformance.md) consistent. The schema tests cover the example manifest and rejected inputs. Device selection and session conformance use the behavioral cases linked above. Run the manifest checks from the repository root with `uv run tests/test_manifest.py`. With Python 3.11 or newer and the script's declared `jsonschema` dependency installed, `python3 tests/test_manifest.py` runs the same checks.

## Contributing device evidence

Identify the model, firmware, host platform and how the observation was obtained. For a write, include the requested change and the device's subsequent report. Label synthetic traces and distinguish observed behavior from an inference. If captures are shared, trim them to the exchange under discussion and remove pairing keys, device addresses, serial numbers and personal device names.
