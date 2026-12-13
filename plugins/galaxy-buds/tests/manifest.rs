use bluebabel_galaxy_buds::{MANIFEST, create_engine};

#[test]
fn manifest_registers_the_buds4_pro_profile() {
    let models: Vec<&str> = MANIFEST.split("[[model]]\n").skip(1).collect();
    assert_eq!(
        models,
        [concat!(
            "id = \"buds4-pro\"\n",
            "service_uuid = \"2e73a4ad-332d-41fc-90e2-16bef06523f2\"\n",
            "pnp = { source = \"bluetooth\", vendor = 0x0075, product = 0xa013 }\n",
        )]
    );
    assert!(create_engine("buds4-pro").is_some());
    assert!(create_engine("other").is_none());
}
