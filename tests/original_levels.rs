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
    for chunk in rows("chunk_spawners") {
        let materials = chunk["material_variants"].as_object().unwrap();
        assert_eq!(materials.len(), 11);
        for m in materials.values() {
            for quality in ["ultra", "high", "medium", "low"] {
                let link = &m[quality];
                assert_eq!(link["kind"], 16);
                assert_eq!(link["rows"].as_array().unwrap().len(), 1);
            }
        }
        let solid = &materials["m_solidVoxelMaterial"]["ultra"];
        if chunk["node"] == "ChunkSpawner" {
            assert_eq!(solid["cEdgeHighlightRange"], serde_json::json!([25., 30.]));
            assert_eq!(solid["rows"], serde_json::json!([[1, 1615]]));
            for (slot, row) in [
                ("ambientOcclusionAtlas", 10494),
                ("edgeNormalAtlas", 10498),
                ("blendNoisemap", 10487),
            ] {
                assert_eq!(
                    solid["textures"][slot]["rows"],
                    serde_json::json!([[1, row]])
                );
            }
        }
    }
    let fog: BTreeSet<_> = rows("fog_settings")
        .iter()
        .map(|f| f["node"].as_str().unwrap())
        .collect();
    assert_eq!(fog.len(), 11);
    let mut time = BTreeSet::new();
    let mut samples = 0;
    for profile in rows("time_of_day") {
        assert!(time.insert(profile["node"].as_str().unwrap()));
        assert!(fog.contains(profile["m_fogSettings"]["name"].as_str().unwrap()));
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
        let pack = packs.entry(*bank).or_insert_with(|| {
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
    let mut tiles = BTreeSet::new();
    let mut widths = [0; 2];
    for voxel in rows("voxels")
        .iter()
        .filter(|v| v["m_addTexturesToAtlas"] == true)
    {
        for (field, link) in voxel.as_object().unwrap() {
            if !field.contains("Map") || link["rows"].is_null() {
                continue;
            }
            let [loc] = link["rows"].as_array().unwrap().as_slice() else {
                panic!("Mehrdeutige Kachel")
            };
            let bank = loc[0].as_u64().unwrap();
            let row = loc[1].as_u64().unwrap() as usize;
            if !tiles.insert((bank, row)) {
                continue;
            }
            let pack = packs.entry(bank).or_insert_with(|| {
                Archive::open(&data.join(format!("ResBank_{bank:04}.bpc"))).unwrap()
            });
            let bytes = pack.read_payload(row).unwrap();
            let tile = bpc_texture::decode_voxel_tile(&bytes).unwrap();
            assert_eq!(tile.width, tile.height);
            match tile.width {
                240 => widths[0] += 1,
                496 => widths[1] += 1,
                n => panic!("Unerwartete Nutzbreite {n}"),
            }
        }
    }
    assert_eq!(widths, [291, 126]);
    let mut checked = BTreeSet::new();
    let mut verify = |kind: &str, link: &Value| {
        let (bank, row) = if kind == "cube" {
            (
                link["bank"].as_u64().unwrap(),
                link["row"].as_u64().unwrap() as usize,
            )
        } else {
            let [at] = link["rows"].as_array().unwrap().as_slice() else {
                panic!("Mehrdeutige Textur")
            };
            (at[0].as_u64().unwrap(), at[1].as_u64().unwrap() as usize)
        };
        let pack = packs.entry(bank).or_insert_with(|| {
            Archive::open(&data.join(format!("ResBank_{bank:04}.bpc"))).unwrap()
        });
        let item = &pack.entries[row];
        let id = item.resource_id;
        assert_eq!(item.kind(), 0);
        assert_eq!(link["id"], format!("0x{id:016x}"));
        if !checked.insert((kind.to_owned(), bank, row)) {
            return;
        }
        let bytes = pack.read_payload(row).unwrap();
        assert_eq!(bytes[..8], id.to_le_bytes());
        match kind {
            "cube" => {
                let faces = bpc_texture::decode_cubemap(&bytes).unwrap();
                assert!(faces.iter().all(|t| t.width == 512 && t.height == 512));
            }
            "sky" => {
                bpc_texture::decode_skydome(&bytes).unwrap();
            }
            "lut" => {
                bpc_texture::ColourLut::decode(&bytes).unwrap();
            }
            _ => unreachable!(),
        }
    };
    assert_eq!(rows("cubemaps").len(), 10);
    for cube in rows("cubemaps") {
        verify("cube", cube)
    }
    assert_eq!(rows("materials").len(), 563);
    for entry in rows("materials") {
        verify("lut", &entry["m_colourLUTTexture"])
    }
    assert_eq!(rows("skydomes").len(), 50);
    for sky in rows("skydomes") {
        for link in [&sky["m_skydomeTexture"], &sky["m_skydomeTextureIslandFog"]]
            .into_iter()
            .chain(sky["m_skydomeTexturePalette"].as_array().unwrap())
        {
            if link["rows"].is_null() {
                assert_eq!(link["id"], "0x0000000000000000");
            } else {
                verify("sky", link)
            }
        }
    }
    let count = |kind: &str| checked.iter().filter(|(k, _, _)| k == kind).count();
    assert_eq!((count("cube"), count("sky"), count("lut")), (10, 61, 261));
    let mut scatter = BTreeSet::new();
    let mut meshes = 0;
    let mut animations = 0;
    let mut materials = 0;
    let mut bound = 0;
    for sector in rows("sectors") {
        for mesh in sector["direct_meshes"].as_array().unwrap() {
            assert_eq!(sector["all_nodes_are_templates"], true);
            assert_eq!(
                mesh["editor_transform"]["scale"],
                serde_json::json!([1., 1., 1.])
            );
            assert_eq!(mesh["actor"]["rows"].as_array().unwrap().len(), 1);
            meshes += 1;
            if let Some(m) = mesh["material_info"].as_object() {
                materials += 1;
                for field in [
                    "m_material1",
                    "m_material2",
                    "m_material3",
                    "m_material4",
                    "m_defaultMaterial",
                ] {
                    let name = m[field]["name"].as_str().unwrap();
                    assert!(name.starts_with("Material_"));
                    if name != "Material_Neutral" {
                        bound += 1;
                    }
                }
            }
            if mesh["animation_set"].is_string() {
                animations += 1;
            }
            if mesh["node"] == "HUB_NPC_FabricShop" {
                assert_eq!(mesh["animation_set"], "a_npc_social_trader_1_anims");
            }
            if sector["sector"] == "SectorScatter" {
                scatter.insert(mesh["node"].as_str().unwrap());
            }
        }
    }
    assert_eq!((materials, bound), (485, 18));
    assert_eq!((meshes, scatter.len(), animations), (1029, 52, 52));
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
