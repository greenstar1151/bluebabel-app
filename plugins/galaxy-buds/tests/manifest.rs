use bluebabel_galaxy_buds::{MANIFEST, create_engine};

#[test]
fn manifest_registers_one_profile_for_the_family() {
    let models: Vec<&str> = MANIFEST.split("[[model]]\n").skip(1).collect();
    assert_eq!(
        models,
        [concat!(
            "id = \"family\"\n",
            "service_uuid = \"2e73a4ad-332d-41fc-90e2-16bef06523f2\"\n",
            "pnp = { source = \"bluetooth\", vendor = 0x0075 }\n",
        )]
    );
    assert!(create_engine("family").is_some());
    assert!(create_engine("other").is_none());
}
