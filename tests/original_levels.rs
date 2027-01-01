//! Optional. Keine Referenzdaten, kein Clientstart und keine Exporte.
use serde_json::Value;
use skysaga_inspector::{bpc::Archive, bpc_texture, levels};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[test]
#[ignore = "braucht die lokale Installation von Build 36731"]
fn original_levels_without_server() {
    let root = PathBuf::from(std::env::var_os("SKYSAGA_TEST_ORIGINAL").unwrap());
    let data = if root.join("Client").is_dir() {
        root.join("Client/Data")
    } else {
        root.join("Data")
    };
    let report = levels::read(&root).unwrap();
    assert_eq!(report["diagnostics"], serde_json::json!([]));
    let rows = |name: &str| report[name].as_array().unwrap();
    assert_eq!(rows("voxels").len(), 149);
    assert_eq!(rows("minimaps").len(), 5);
    assert_eq!(rows("chunk_spawners").len(), 2);
    assert_eq!(rows("environments").len(), 170);
    let mut time = BTreeSet::new();
    let mut samples = 0;
    for profile in rows("time_of_day") {
        assert!(time.insert(profile["node"].as_str().unwrap()));
        samples += profile["m_timeOfDayParams"].as_array().unwrap().len();
    }
    assert_eq!((time.len(), samples), (47, 411));
    for env in rows("environments") {
        for field in [
            "m_skydome",
            "m_timeOfDayData",
            "m_cloudData",
            "m_envEffectsData",
        ] {
            assert!(env[field]["name"].is_string());
        }
        assert!(time.contains(env["m_timeOfDayData"]["name"].as_str().unwrap()));
    }
    let mut textures = BTreeMap::new();
    let mut sides = 0;
    for voxel in rows("voxels") {
        for face in [
            "m_topColourMap",
            "m_sideColourMap",
            "m_bottomColourMap",
            "m_icon",
        ] {
            let entry = &voxel[face];
            if matches!(face, "m_sideColourMap" | "m_bottomColourMap")
                && voxel["m_useTopTexturesForAllSides"] == true
            {
                assert_eq!(entry["id"], "0x0000000000000000");
                continue;
            }
            if face == "m_sideColourMap" {
                sides += 1
            }
            let [target] = entry["rows"].as_array().unwrap().as_slice() else {
                panic!("Textur nicht eindeutig")
            };
            let bank = target[0].as_u64().unwrap();
            let row = target[1].as_u64().unwrap() as usize;
            textures.insert((bank, row), entry["id"].as_str().unwrap());
        }
    }
    assert_eq!(sides, 30);
    let mut packs = BTreeMap::new();
    for ((bank, row), id) in &textures {
        let pack = packs.entry(bank).or_insert_with(|| {
            Archive::open(&data.join(format!("ResBank_{bank:04}.bpc"))).unwrap()
        });
        let bytes = pack.read_payload(*row).unwrap();
        assert_eq!(
            format!(
                "0x{:016x}",
                u64::from_le_bytes(bytes[..8].try_into().unwrap())
            ),
            *id
        );
        bpc_texture::decode(&bytes).unwrap();
    }
    eprintln!(
        "{} verschiedene Farbtexturen und Icons dekodiert",
        textures.len()
    );
    let mut scatter = BTreeSet::new();
    let mut meshes = 0;
    for sector in rows("sectors") {
        for mesh in sector["direct_meshes"].as_array().unwrap() {
            assert_eq!(sector["all_nodes_are_templates"], true);
            assert_eq!(mesh["actor"]["rows"].as_array().unwrap().len(), 1);
            meshes += 1;
            if sector["sector"] == "SectorScatter" {
                scatter.insert(mesh["node"].as_str().unwrap());
            }
        }
    }
    assert_eq!((meshes, scatter.len()), (1029, 52));
    for (phase, groups, total) in [
        ("m_initialPlacement", 19, 57),
        ("m_dynamicPlacement", 7, 27),
    ] {
        let rules = report["scatter"][phase].as_array().unwrap();
        assert_eq!(rules.len(), groups);
        let mut count = 0;
        for group in rules {
            assert!(group["voxel"]["candidate"].is_string());
            let biomes = group["biomes"].as_array().unwrap();
            for action in group["default"]
                .as_array()
                .unwrap()
                .iter()
                .chain(biomes.iter().flat_map(|b| {
                    assert!(b["biome"]["candidate"].is_string());
                    b["actions"].as_array().unwrap()
                }))
            {
                count += 1;
                assert!(action["class"].is_string());
                let args = &action["parameters"];
                let check = |v: &Value| assert!(scatter.contains(v["name"].as_str().unwrap()));
                for field in ["m_meshCRC", "m_altMeshCRC"] {
                    if let Some(v) = args.get(field) {
                        check(v)
                    }
                }
                if let Some(list) = args["m_meshList"].as_array() {
                    list.iter().for_each(check)
                }
                if let Some(effect) = args.get("m_effect") {
                    assert!(effect["name"].is_string())
                }
            }
        }
        assert_eq!(count, total);
    }
}
