use skysaga_inspector::{AssetKind, bpc_mesh, build_catalog};

#[test]
#[ignore = "benötigt die lokale Originalinstallation"]
fn meshes_load_with_geometry_and_optional_textures() {
    let Ok(original) = std::env::var("SKYSAGA_TEST_ORIGINAL") else {
        return;
    };
    let root = std::path::Path::new(&original);
    let reference = std::env::var("SKYSAGA_TEST_REFERENCE")
        .ok()
        .map(std::path::PathBuf::from);
    let catalog = build_catalog(root, reference.as_deref()).unwrap();
    let mut with_mesh = 0;
    let mut with_tex = 0;
    let mut rendered = 0;
    for asset in catalog.assets.iter().filter(|a| a.kind == AssetKind::Model) {
        let Some(data) = asset.data.as_ref() else {
            continue;
        };
        let Some((mesh, texture)) = bpc_mesh::load_model(root, data) else {
            continue;
        };
        with_mesh += 1;
        if texture.is_some() {
            with_tex += 1;
        }
        let (width, height, rgba) = bpc_mesh::rasterize(&mesh, texture.as_ref());
        assert!(width > 0 && height > 0);
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        let covered = rgba
            .chunks(4)
            .filter(|p| p[0] != 24 || p[1] != 28 || p[2] != 32)
            .count();
        if covered > 0 {
            rendered += 1;
        }
    }
    assert!(with_mesh > 100, "nur {with_mesh} Modelle mit Geometrie");
    assert!(
        rendered > 100,
        "nur {rendered} Modelle mit sichtbarer Geometrie"
    );
    assert!(with_tex > 100, "nur {with_tex} Modelle mit Textur");
    eprintln!(
        "Modelle mit Geometrie: {with_mesh}, davon mit Textur: {with_tex}, sichtbar gerendert: {rendered}"
    );
}
