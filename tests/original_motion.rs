use skysaga_inspector::{AssetKind, SourceKind, bpc_mesh, build_catalog};
use std::collections::HashMap;
use std::path::PathBuf;

#[test]
#[ignore = "braucht die lokale Installation von Build 36731"]
fn original_motion_changes_vertices_and_preserves_topology() {
    let root = PathBuf::from(std::env::var_os("SKYSAGA_TEST_ORIGINAL").unwrap());
    let reference = std::env::var_os("SKYSAGA_TEST_REFERENCE").map(PathBuf::from);
    let catalog = build_catalog(&root, reference.as_deref()).unwrap();
    let sets: HashMap<_, _> = catalog
        .assets
        .iter()
        .enumerate()
        .filter(|(_, a)| a.kind == AssetKind::Animation && a.source.kind == SourceKind::Original)
        .map(|(i, a)| (&a.id, (i, a.data.as_ref().unwrap())))
        .collect();
    let mut matched = 0;
    let mut played = 0;
    let mut posed = 0;
    let mut unbound = 0;
    let mut tested = 0;
    for model in catalog.assets.iter().filter(|a| a.kind == AssetKind::Model) {
        let data = model.data.as_ref().unwrap();
        if data["point_cloud"] == true || data["parts"].as_array().is_none_or(|v| v.is_empty()) {
            continue;
        }
        let links: Vec<_> = model
            .references
            .iter()
            .flat_map(|r| &r.target_ids)
            .filter_map(|id| sets.get(id).copied())
            .collect();
        if links.is_empty() {
            continue;
        }
        let sources: Vec<_> = links
            .iter()
            .map(|(i, d)| (*i, d["actor"].clone()))
            .collect();
        let mut mesh = bpc_mesh::load_with_motion(&root, data, &sources).unwrap();
        let motion = mesh.motion.as_mut().unwrap();
        let mut moves = false;
        let mut poses = false;
        for (i, set) in links {
            if !motion.supports(i) {
                eprintln!(
                    "Ohne passende Bindung · {} · {}",
                    model.key, catalog.assets[i].key
                );
                unbound += 1;
                continue;
            }
            for c in set["Anims"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|g| g["Clips"].as_array().unwrap())
            {
                if c["Moving"] != true && c["Pose"] != true {
                    continue;
                }
                let idx = c["Index"].as_u64().unwrap() as usize;
                if c["Moving"] == true && !motion.affects(i, idx) {
                    continue;
                }
                let start = motion
                    .sample(i, idx, 0.)
                    .unwrap_or_else(|| panic!("{} Clip {idx}", model.key));
                tested += 1;
                assert_eq!(start.len(), mesh.parts.len());
                for (a, b) in start.iter().zip(&mesh.parts) {
                    assert_eq!(a.positions.len(), b.mesh.positions.len());
                    assert!(a.positions.iter().flatten().all(|v| v.is_finite()));
                }
                if c["Pose"] == true {
                    poses = true;
                    continue;
                }
                let duration = c["Length"].as_f64().unwrap() as f32;
                let original: Vec<_> = start.iter().flat_map(|m| &m.positions).copied().collect();
                let mut changed = false;
                for time in [duration * 0.25, duration * 0.5, duration * 0.75, duration]
                    .into_iter()
                    .chain((1..=30).map(|k| k as f32 / 30.))
                {
                    let pose = motion.sample(i, idx, time).unwrap();
                    changed |= pose
                        .iter()
                        .flat_map(|m| &m.positions)
                        .zip(&original)
                        .any(|(a, b)| (0..3).any(|j| (a[j] - b[j]).abs() > 0.0001));
                    if changed {
                        break;
                    }
                }
                assert!(changed, "Keine Änderung bei {} {}", model.key, c["Name"]);
                moves = true;
            }
        }
        matched += 1;
        played += usize::from(moves);
        posed += usize::from(poses);
    }
    eprintln!(
        "{matched} Modelle, {played} mit Bewegung, {posed} mit Posen, {tested} Clipzuordnungen, {unbound} ohne Bindung"
    );
    assert!(played > 0 && posed > 0);
}
