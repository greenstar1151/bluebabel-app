# /// script
# requires-python = ">=3.11"
# dependencies = ["jsonschema==4.26.0"]
# ///
import json
import tomllib
import unittest
from pathlib import Path

from jsonschema import Draft202012Validator, validators


SPEC = Path(__file__).resolve().parents[1] / "spec" / "0.2"

# TOML distinguishes an integer from a float even when both have the same value.
TomlValidator = validators.extend(
    Draft202012Validator,
    type_checker=Draft202012Validator.TYPE_CHECKER.redefine(
        "integer", lambda _checker, value: type(value) is int
    ),
)


class ManifestTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        schema = json.loads((SPEC / "manifest.schema.json").read_text(encoding="utf-8"))
        Draft202012Validator.check_schema(schema)
        cls.validator = TomlValidator(schema)
        with (SPEC / "examples" / "plugin.toml").open("rb") as stream:
            cls.example = tomllib.load(stream)

    def test_example(self):
        self.validator.validate(self.example)

    def test_plugins(self):
        root = SPEC.parents[1]
        for plugin in sorted(path for path in root.glob("plugins/*") if path.is_dir()):
            with self.subTest(plugin=plugin.name):
                with (plugin / "plugin.toml").open("rb") as stream:
                    manifest = tomllib.load(stream)
                with (plugin / "Cargo.toml").open("rb") as stream:
                    package = tomllib.load(stream)["package"]
                self.validator.validate(manifest)
                self.assertEqual(manifest["id"], plugin.name)
                self.assertEqual(manifest["version"], package["version"])

    def test_release_versions(self):
        valid = ("0.0.0", "1.2.3-0", "1.2.3-00a.0+001", "1.2.3--.A-2+000.00")
        invalid = (
            "1.2", "01.2.3", "1.2.3-01", "1.2.3-a.01+7", "1.2.3+",
            "1.2.3+a..b", "v1.2.3", "1.2.3\n", "1.2.3-β",
        )
        for version in valid:
            with self.subTest(version=version):
                self.validator.validate(self.example | {"version": version})
        for version in invalid:
            with self.subTest(version=version):
                self.assertFalse(self.validator.is_valid(self.example | {"version": version}))

    def test_manifest_fields(self):
        for key in self.example:
            with self.subTest(missing=key):
                partial = self.example.copy()
                del partial[key]
                self.assertFalse(self.validator.is_valid(partial))
        for patch in ({"format": 0.2}, {"format": "0.1"}, {"model": []}, {"extra": 1}):
            with self.subTest(patch=patch):
                self.assertFalse(self.validator.is_valid(self.example | patch))

    def test_identifiers(self):
        for name in ("a", "g2-4-b", "a" * 64):
            with self.subTest(name=name):
                self.validator.validate(self.example | {"id": name})
        for name in ("", "0a", "A", "a-", "a--b", "a_b", "a\n", "a" * 65):
            with self.subTest(name=name):
                self.assertFalse(self.validator.is_valid(self.example | {"id": name}))

    def test_model_and_pnp_fields(self):
        model = self.example["model"][2]
        pnp = model["pnp"]
        for valid in (
            {"source": "bluetooth", "vendor": 0, "product": 65535},
            {"source": "bluetooth", "vendor": 65535},
        ):
            with self.subTest(pnp=valid):
                self.validator.validate(self.example | {"model": [model | {"pnp": valid}]})

        invalid = [
            {"id": "Unknown"},
            {"service_uuid": model["service_uuid"].upper()},
            {"service_uuid": model["service_uuid"] + "\n"},
            {"service_uuid": "1101"},
            {"extra": 1},
            {"pnp": {"vendor": 1, "product": 2}},
            {"pnp": {"source": "usb", "product": 2}},
            {"pnp": pnp | {"source": "other"}},
            {"pnp": pnp | {"vendor": -1}},
            {"pnp": pnp | {"product": 65536}},
            {"pnp": pnp | {"vendor": "1234"}},
            {"pnp": pnp | {"vendor": True}},
            {"pnp": pnp | {"product": 1.0}},
            {"pnp": pnp | {"extra": 1}},
        ]
        for patch in invalid:
            with self.subTest(patch=patch):
                self.assertFalse(self.validator.is_valid(self.example | {"model": [model | patch]}))

    def test_assigned_service_requires_a_pnp_product(self):
        assigned_service = "00001101-0000-1000-8000-00805f9b34fb"
        for profile in self.example["model"]:
            with self.subTest(profile=profile["id"]):
                model = profile | {"service_uuid": assigned_service}
                self.assertEqual(
                    self.validator.is_valid(self.example | {"model": [model]}),
                    "product" in profile.get("pnp", {}),
                )


if __name__ == "__main__":
    unittest.main()
