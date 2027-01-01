use super::*;

fn sample_geo() -> Value {
    json!({
        "CharacterAttachments": [{
            "Name":"Fin", "LockedToTribe":"Fish", "PrimaryLocation":"Back"
        }],
        "CharacterCustomisationLists": [{
            "Name":"Reef", "Entries":[{
                "Frequency":1, "Tribe":"Fish",
                "AttachmentEntries":{"Back":{"ValidAttachments":{"Values":[
                    {"CharacterAttachment":"Fin"}, {"CharacterAttachment":"Fin"}
                ]}}}
            }]
        }]
    })
}

fn asset(key: &str, kind: AssetKind, data: Value) -> Asset {
    let src = if kind == AssetKind::Model {
        source(SourceKind::Original, "example.bpc", Some(REFERENCE_BUILD))
    } else {
        source(
            SourceKind::ReferenceBundle,
            "Entities.json",
            Some(REFERENCE_BUILD),
        )
    };
    Asset {
        id: format!("sample/{key}"),
        name: key.into(),
        key: key.into(),
        kind,
        status: AssetStatus::Metadata,
        source: src,
        references: Vec::new(),
        data: Some(data),
        size_bytes: None,
    }
}

fn model(key: &str, alias: &str) -> Asset {
    asset(
        key,
        AssetKind::Model,
        json!({"parts":[{}], "entities":[alias]}),
    )
}

fn assets() -> Vec<Asset> {
    vec![
        model("o_crea_fish_large", "LargeFish"),
        model("o_crea_fin", "Fin"),
        asset(
            "LargeFish",
            AssetKind::Entity,
            json!({
                "parameters":{"customisationlistcrc":{"value":"reef"}}
            }),
        ),
    ]
}

fn read(geo: &Value) -> Features {
    let mut features = Features::default();
    features.read(
        geo,
        &source(
            SourceKind::ReferenceBundle,
            "GeoData.json",
            Some(REFERENCE_BUILD),
        ),
    );
    features
}

fn assert_unlinked(items: &[Asset]) {
    for a in items {
        assert!(a.references.is_empty(), "unexpected link on {}", a.key);
        let data = a.data.as_ref().unwrap();
        assert!(data.get("features").is_none() && data.get("feature_of").is_none());
    }
}

#[test]
fn links_both_ways_once_and_keeps_a_specific_variant() {
    let geo = sample_geo();
    let mut items = assets();
    items.push(model("o_crea_fish", "CustomisableFish"));
    read(&geo).link(&mut items, &Meshes::new());
    for (from, to, pointer) in [(0, 1, "/features/0"), (1, 0, "/feature_of/0")] {
        let a = &items[from];
        let target = &items[to];
        let [link] = a.references.as_slice() else {
            panic!("expected exactly one link")
        };
        assert_eq!(link.status, ReferenceStatus::Resolved);
        assert_eq!(link.evidence, Some(ReferenceEvidence::CreatureAttachment));
        assert_eq!(link.target_kind, AssetKind::Model);
        assert_eq!(link.target_ids.as_slice(), std::slice::from_ref(&target.id));
        assert_eq!(link.target_key, target.key);
        assert_eq!(link.pointer, pointer);
        let record = a.data.as_ref().unwrap().pointer(pointer).unwrap();
        assert_eq!(record["model"], target.key);
        let options = record["options"].as_array().unwrap();
        assert_eq!(options.len(), 1);
        assert_eq!(options[0]["slot"], "Back");
        assert_eq!(options[0]["list"], "Reef");
        assert_eq!(options[0]["parent_entity"], "LargeFish");
        assert_eq!(options[0]["attachment"], "Fin");
        let path = link.source.pointer.as_deref().unwrap();
        assert_eq!(geo.pointer(path).unwrap(), "Fin");
    }
    assert_unlinked(&items[2..]);
}

#[test]
fn rejects_wrong_tribe_slot_or_inactive_entries() {
    for (field, value) in [
        ("Tribe", json!("Bird")),
        ("Frequency", json!(0)),
        (
            "AttachmentEntries",
            json!({
                "HeadFront":{"ValidAttachments":{"Values":[{"CharacterAttachment":"Fin"}]}}
            }),
        ),
    ] {
        let mut geo = sample_geo();
        geo["CharacterCustomisationLists"][0]["Entries"][0][field] = value;
        let mut items = assets();
        read(&geo).link(&mut items, &Meshes::new());
        assert_unlinked(&items);
    }
}

#[test]
fn rejects_ambiguous_names_in_profiles_attachments_and_models() {
    for table in ["CharacterAttachments", "CharacterCustomisationLists"] {
        let mut geo = sample_geo();
        let mut duplicate = geo[table][0].clone();
        duplicate["Name"] = json!(duplicate["Name"].as_str().unwrap().to_uppercase());
        geo[table].as_array_mut().unwrap().push(duplicate);
        let mut items = assets();
        read(&geo).link(&mut items, &Meshes::new());
        assert_unlinked(&items);
    }
    let mut items = assets();
    items.push(model("o_crea_fin_alternate", "FIN"));
    read(&sample_geo()).link(&mut items, &Meshes::new());
    assert_unlinked(&items);
}

#[test]
fn unresolved_export_and_missing_surface_do_not_produce_links() {
    let features = read(&sample_geo());
    let mut items = assets();
    features.link(&mut items, &Meshes::from([("Fin".to_owned(), None)]));
    assert_unlinked(&items);
    items[1].data.as_mut().unwrap()["point_cloud"] = json!(true);
    features.link(&mut items, &Meshes::new());
    assert_unlinked(&items);
}

#[test]
fn fallback_records_tribe_evidence_separately() {
    let mut items = vec![
        model("o_crea_fish", "CustomisableFish"),
        model("o_crea_fin", "Fin"),
    ];
    read(&sample_geo()).link(&mut items, &Meshes::new());
    for item in &items {
        assert_eq!(item.references.len(), 1);
        let r = &item.references[0];
        assert_eq!(r.evidence, Some(ReferenceEvidence::CreatureType));
        assert_eq!(
            r.source.pointer.as_deref(),
            Some("/CharacterAttachments/0/LockedToTribe")
        );
    }
}

#[test]
fn style_alias_reaches_all_variants_of_exactly_the_same_actor() {
    let mut items = assets();
    items[0].data.as_mut().unwrap()["actor"] = json!({"resource_id":"1234567890ABCDEF"});
    items[1].data.as_mut().unwrap()["entities"] = json!(["Dorsal"]);
    let mut variant = model("o_crea_fish_large_a_swim_anims", "FishSwimming");
    variant.data.as_mut().unwrap()["actor"] = json!({"resource_id":"1234567890ABCDEF"});
    items.push(variant);
    items.push(model("o_crea_fish_small", "SmallFish"));
    let mut features = read(&sample_geo());
    features
        .styles
        .insert("fin".into(), Some(bpc_crc::crc32(b"dorsal", 0)));
    features.link(&mut items, &Meshes::new());
    let row = &items[3].data.as_ref().unwrap()["features"][0];
    assert_eq!(row["model"], items[1].key);
    assert_eq!(row["options"][0]["shared_actor"], items[0].key);
    assert_eq!(items[1].references.len(), 2);
    assert_unlinked(&items[4..]);
}

#[test]
fn tribe_body_uses_only_a_unique_animation_for_its_profile() {
    let mut geo = sample_geo();
    geo["ExportedEntityInfos"] = json!([{"Name":"LargeFish","AnimSet":"swim"}]);
    let mut items = assets();
    items[0].data.as_mut().unwrap()["entities"] = json!(["Torso"]);
    items.push(model("o_crea_fish_head", "Head"));
    let mut anim = asset("swim", AssetKind::Animation, json!({}));
    anim.source.kind = SourceKind::Original;
    items.push(anim);
    let mut features = read(&geo);
    for role in ["Head", "Torso"] {
        features.bodies.entry("fish".into()).or_default().insert(
            role.into(),
            Some((
                bpc_crc::crc32(role.to_ascii_lowercase().as_bytes(), 0),
                items[0].source.clone(),
            )),
        );
    }
    features.link(&mut items, &Meshes::new());
    assert!(
        items[0]
            .references
            .iter()
            .any(|r| r.target_kind == AssetKind::Animation && r.target_key == "swim")
    );
    assert!(items[0].references.iter().any(|r| r.evidence
        == Some(ReferenceEvidence::CreatureBody)
        && r.target_key == items[3].key));
}
