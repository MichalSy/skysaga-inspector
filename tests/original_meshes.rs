use skysaga_inspector::{AssetKind, ReferenceEvidence, ReferenceStatus, bpc_mesh, build_catalog};
use std::path::PathBuf;

#[test]
#[ignore = "benötigt die lokale Originalinstallation"]
fn meshes_load_with_geometry_and_optional_textures() {
    let root = PathBuf::from(
        std::env::var_os("SKYSAGA_TEST_ORIGINAL").expect("SKYSAGA_TEST_ORIGINAL setzen"),
    );
    let reference = std::env::var_os("SKYSAGA_TEST_REFERENCE").map(PathBuf::from);
    let catalog = build_catalog(&root, reference.as_deref()).unwrap();
    let mut original_clips = 0;
    let mut sets = std::collections::HashMap::new();
    for a in catalog
        .assets
        .iter()
        .filter(|a| a.kind == AssetKind::Animation)
    {
        let Some(anims) = a.data.as_ref().and_then(|d| d["Anims"].as_array()) else {
            continue;
        };
        if anims.is_empty() {
            continue;
        }
        let original = a.source.kind == skysaga_inspector::SourceKind::Original;
        let mut timed = false;
        for clip in anims
            .iter()
            .filter_map(|row| row["Clips"].as_array())
            .flatten()
        {
            if original {
                original_clips += 1;
                assert!(clip["Name"].as_str().is_some_and(|s| !s.is_empty()));
                assert!(clip["Length"].as_f64().is_some_and(|s| s >= 0.));
            }
            timed |= clip["Length"].as_f64().is_some_and(|s| s > 0.);
        }
        sets.insert(&a.id, (original, timed));
    }
    let mut timed_models = 0;
    let mut original_models = 0;
    let mut triangles = 0;
    let mut textured = 0;
    let mut points = 0;
    let mut animated = 0;
    let mut derived = 0;
    let mut metadata = 0;
    for asset in catalog.assets.iter().filter(|a| a.kind == AssetKind::Model) {
        let data = asset.data.as_ref().unwrap();
        let links: Vec<_> = asset
            .references
            .iter()
            .filter_map(|r| {
                if r.target_kind != AssetKind::Animation || r.status != ReferenceStatus::Resolved {
                    return None;
                }
                let [id] = r.target_ids.as_slice() else {
                    return None;
                };
                sets.get(id)
            })
            .collect();
        animated += usize::from(!links.is_empty());
        timed_models += usize::from(links.iter().any(|v| v.1));
        original_models += usize::from(links.iter().any(|v| v.0));
        if data["parts"].as_array().is_none_or(|p| p.is_empty()) {
            metadata += 1;
            continue;
        }
        let model = bpc_mesh::load_model(&root, data)
            .unwrap_or_else(|| panic!("{} nicht lesbar", asset.key));
        assert_eq!(model.parts.len(), model.expected_parts, "{}", asset.key);
        if model.parts.iter().any(|p| p.points) {
            assert_eq!(data["point_cloud"], true);
            points += 1;
        } else {
            assert!(
                model.parts.iter().any(|p| p.mesh.has_surface()),
                "{}",
                asset.key
            );
            triangles += 1;
            textured += usize::from(model.parts.iter().all(|p| p.texture.is_some()));
            derived += usize::from(
                asset
                    .references
                    .iter()
                    .any(|r| r.evidence == Some(ReferenceEvidence::MeshTextureName)),
            );
        }
        for part in model.parts {
            if let Some(i) = part.texture {
                assert!(i < model.textures.len());
                assert_eq!(part.mesh.uvs.len(), part.mesh.positions.len());
                assert!(part.mesh.uvs.iter().flatten().all(|v| v.is_finite()));
            }
            assert!(!part.mesh.indices.is_empty());
            assert!(part.points || part.mesh.indices.len().is_multiple_of(3));
            assert!(
                part.mesh
                    .indices
                    .iter()
                    .all(|&i| (i as usize) < part.mesh.positions.len())
            );
            assert!(part.mesh.positions.iter().flatten().all(|v| v.is_finite()));
        }
    }
    eprintln!(
        "{triangles} Dreiecksmodelle, {textured} vollständig texturiert (davon {derived} über Namen), {points} Punktwolken, {metadata} Metadaten, {animated} mit Animationen"
    );
    eprintln!(
        "{original_clips} Originalclips einschließlich Gesamtspuren, {original_models} Modelle mit Originalclips, {timed_models} Modelle mit einer Dauer über null"
    );
    assert!(original_clips > 0 && original_models > 0 && timed_models > 0);
    assert!(triangles > 2000 && textured > 2000 && points > 100);
    if reference.is_some() {
        assert!(animated > 0);
    }
}
