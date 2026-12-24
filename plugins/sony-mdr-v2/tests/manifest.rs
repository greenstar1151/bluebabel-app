use bluebabel_sony_mdr_v2::{MANIFEST, create_engine};

#[test]
fn manifest_registers_each_model_and_a_family_profile_for_each_id_source() {
    const SERVICE: &str = "service_uuid = \"956c7b26-d49a-4ba8-b03f-b17d393cb6e2\"";
    let models: Vec<&str> = MANIFEST
        .split("[[model]]\n")
        .skip(1)
        .map(str::trim)
        .collect();
    let expected = [
        (
            "wh-1000xm6",
            "source = \"usb\", vendor = 0x054c, product = 0x0f8a",
        ),
        (
            "wh-1000xm5",
            "source = \"usb\", vendor = 0x054c, product = 0x0df0",
        ),
        (
            "wh-ch520",
            "source = \"usb\", vendor = 0x054c, product = 0x0ead",
        ),
        ("family-usb-id", "source = \"usb\", vendor = 0x054c"),
        (
            "family-bluetooth-id",
            "source = \"bluetooth\", vendor = 0x054c",
        ),
    ];
    assert_eq!(
        models,
        expected.map(|(id, pnp)| format!("id = \"{id}\"\n{SERVICE}\npnp = {{ {pnp} }}"))
    );
    for (id, _) in expected {
        assert!(create_engine(id).is_some());
    }
}
