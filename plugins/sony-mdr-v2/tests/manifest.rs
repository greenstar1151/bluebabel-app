use bluebabel_sony_mdr_v2::{MANIFEST, create_engine};

#[test]
fn manifest_registers_the_wh_1000xm6_profile() {
    let models: Vec<&str> = MANIFEST.split("[[model]]\n").skip(1).collect();
    assert_eq!(
        models,
        [concat!(
            "id = \"wh-1000xm6\"\n",
            "service_uuid = \"956c7b26-d49a-4ba8-b03f-b17d393cb6e2\"\n",
            "pnp = { source = \"usb\", vendor = 0x054c, product = 0x0f8a }\n",
        )]
    );
    assert!(create_engine("wh-1000xm6").is_some());
}
