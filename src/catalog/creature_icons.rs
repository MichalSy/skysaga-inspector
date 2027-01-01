//! Gruppenbilder und NPC-Porträts aus GeoData. Ein Gruppensymbol beschreibt
//! die verknüpfte Kreaturenart, nicht eine bestimmte Modellvariante.
use super::*;
use std::collections::HashSet;

struct Icon<'a> {
    name: &'a str,
    source: String,
    pointer: &'static str,
    evidence: ReferenceEvidence,
}

type Candidates<'a> = HashMap<&'a str, Option<Icon<'a>>>;
type Meshes = HashMap<String, Option<(String, Provenance)>>;

fn add<'a>(icons: &mut Candidates<'a>, mesh: &'a str, icon: Icon<'a>) {
    icons
        .entry(mesh)
        .and_modify(|previous| {
            if previous.as_ref().is_some_and(|p| {
                p.pointer != icon.pointer || !p.name.eq_ignore_ascii_case(icon.name)
            }) {
                *previous = None;
            }
        })
        .or_insert(Some(icon));
}

fn key<'a>(row: &'a Value, field: &str) -> Option<&'a str> {
    row.get(field)?
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 256 && s.is_ascii())
}

fn rows<'a>(row: &'a Value, field: &str) -> &'a [Value] {
    row.get(field)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn collect<'a>(geo: &'a Value, meshes: &'a Meshes) -> Option<Candidates<'a>> {
    let rows_total = ["CreatureLists", "CreatureSets", "NPCs"]
        .iter()
        .map(|field| rows(geo, field).len())
        .sum::<usize>();
    let mut budget = 65_536usize.checked_sub(rows_total)?;
    let mut entities = HashMap::new();
    let mut counts = HashMap::<_, usize>::new();
    for (name, entry) in meshes {
        let mesh = entry.as_ref().map(|(mesh, _)| mesh.as_str());
        entities
            .entry(name.to_ascii_lowercase())
            .and_modify(|v| *v = None)
            .or_insert(mesh);
        if let Some(mesh) = mesh {
            *counts.entry(mesh).or_default() += 1;
        }
    }
    let mut lists = HashMap::new();
    for list in rows(geo, "CreatureLists") {
        if let Some(name) = key(list, "Name") {
            lists
                .entry(name)
                .and_modify(|v| *v = None)
                .or_insert(Some(rows(list, "CreatureListEntries")));
        }
    }
    // Bei Überschreitung keine Teilmenge als eindeutig ausgeben.
    let mut icons = Candidates::new();
    for (i, set) in rows(geo, "CreatureSets").iter().enumerate() {
        let Some(icon) = key(set, "Icon") else {
            continue;
        };
        let Some((_, species)) = icon.rsplit_once('_').filter(|(_, s)| !s.is_empty()) else {
            continue;
        };
        let mut pending = Vec::new();
        let mut visited = HashSet::new();
        for kind in set["CreatureSetTypes"]
            .as_object()
            .into_iter()
            .flat_map(|o| o.values())
        {
            for entry in rows(kind, "CreatureSetEntries") {
                budget = budget.checked_sub(1)?;
                if let Some(list) = key(entry, "CreatureList") {
                    pending.push(list);
                }
            }
        }
        while let Some(list) = pending.pop() {
            if !visited.insert(list) {
                continue;
            }
            let Some(Some(entries)) = lists.get(list) else {
                continue;
            };
            for entry in *entries {
                budget = budget.checked_sub(1)?;
                if let Some(next) = key(entry, "SubList") {
                    pending.push(next);
                    continue;
                }
                let Some(name) = key(entry, "Name") else {
                    continue;
                };
                let Some(Some(mesh)) = entities.get(&name.to_ascii_lowercase()) else {
                    continue;
                };
                // Gemischte Gruppen enthalten auch Begleiter und teils fremde
                // Platzhalter. Der Artname muss im Entitätsschlüssel stehen.
                if !name.split('_').any(|part| {
                    part.len().checked_sub(species.len()).is_some_and(|at| {
                        (at == 0 || part.as_bytes()[at].is_ascii_uppercase())
                            && part[at..].eq_ignore_ascii_case(species)
                    })
                }) {
                    continue;
                }
                add(
                    &mut icons,
                    mesh,
                    Icon {
                        name: icon,
                        source: format!("/CreatureSets/{i}/Icon"),
                        pointer: "/image/creature_set_icon",
                        evidence: ReferenceEvidence::CreatureSetIcon,
                    },
                );
            }
        }
    }
    for (i, npc) in rows(geo, "NPCs").iter().enumerate() {
        let (Some(name), Some(display), Some(image)) =
            (key(npc, "Name"), key(npc, "DisplayName"), key(npc, "Image"))
        else {
            continue;
        };
        let Some(Some(mesh)) = entities.get(&display.to_ascii_lowercase()) else {
            continue;
        };
        // Die Anzeige-ID allein ist kein Entitätsverweis. Auch der NPC-Schlüssel
        // muss passen, und das Modell darf nicht mehreren Entitäten dienen.
        let display = display.replace('_', "");
        if counts.get(mesh) == Some(&1)
            && !display.is_empty()
            && name
                .split_once('_')
                .is_some_and(|(_, suffix)| suffix.replace('_', "").eq_ignore_ascii_case(&display))
        {
            add(
                &mut icons,
                mesh,
                Icon {
                    name: image,
                    source: format!("/NPCs/{i}/Image"),
                    pointer: "/image/npc_portrait",
                    evidence: ReferenceEvidence::NpcPortrait,
                },
            );
        }
    }
    Some(icons)
}

pub(super) fn link(assets: &mut [Asset], origin: &Provenance, geo: &Value, meshes: &Meshes) {
    let Some(icons) = collect(geo, meshes) else {
        return;
    };
    if icons.is_empty() {
        return;
    }
    let mut textures = HashMap::new();
    let mut models = Vec::new();
    for (i, asset) in assets.iter().enumerate() {
        if asset.kind == AssetKind::BpcTexture
            && asset.source.kind == SourceKind::Original
            && asset
                .source
                .build
                .is_none_or(|build| Some(build) == origin.build)
            && let Some(data) = &asset.data
            && let Some(id) = data["resource_id"]
                .as_str()
                .and_then(|s| u64::from_str_radix(s, 16).ok())
        {
            textures
                .entry(id)
                .and_modify(|v| *v = None)
                .or_insert(Some(i));
        } else if asset.kind == AssetKind::Model
            && asset.source.kind == SourceKind::ReferenceBundle
            && let Some(Some(icon)) = icons.get(asset.key.as_str())
        {
            models.push((i, icon));
        }
    }
    for (i, icon) in models {
        let Some(Some(j)) = textures.get(&models::id(icon.name)) else {
            continue;
        };
        let texture = &mut assets[*j];
        let Some(data) = texture.data.as_mut().and_then(Value::as_object_mut) else {
            continue;
        };
        if let Some(name) = data.get("name").and_then(Value::as_str) {
            if !name.eq_ignore_ascii_case(icon.name) {
                continue;
            }
        } else {
            data.insert("name".into(), Value::from(icon.name));
            data.insert("name_origin".into(), Value::from("resource_id"));
            texture.key = icon.name.to_owned();
            texture.name = texture.key.clone();
        }
        let reference = Reference {
            pointer: icon.pointer.into(),
            source: Provenance {
                pointer: Some(icon.source.clone()),
                ..origin.clone()
            },
            target_kind: AssetKind::BpcTexture,
            target_key: texture.key.clone(),
            status: ReferenceStatus::Resolved,
            evidence: Some(icon.evidence),
            target_ids: vec![texture.id.clone()],
        };
        assets[i].references.push(reference);
    }
}

/// Eine Animationsvariante kann denselben Actor benutzen, obwohl kein
/// eigener Eintrag in der Kreaturenliste existiert. Porträts bleiben exklusiv.
pub(super) fn share(assets: &mut [Asset], variants: &[usize]) {
    if variants.len() < 2 {
        return;
    }
    let mut group = None::<Reference>;
    for &i in variants {
        for r in &assets[i].references {
            if r.evidence != Some(ReferenceEvidence::CreatureSetIcon) {
                continue;
            }
            if r.status != ReferenceStatus::Resolved
                || r.target_ids.len() != 1
                || group
                    .as_ref()
                    .is_some_and(|known| known.target_ids != r.target_ids)
            {
                return;
            }
            group = Some(r.clone());
        }
    }
    let Some(mut reference) = group else { return };
    reference.evidence = Some(ReferenceEvidence::CreatureActorIcon);
    for &i in variants {
        if !assets[i]
            .references
            .iter()
            .any(|r| r.pointer.starts_with("/image/"))
        {
            assets[i].references.push(reference.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn origin() -> Provenance {
        source(
            SourceKind::ReferenceBundle,
            "GeoData.json",
            Some(REFERENCE_BUILD),
        )
    }

    fn fixture() -> (Value, Meshes, Vec<Asset>) {
        let geo = json!({
            "CreatureSets":[{"Icon":"t_group_owl","CreatureSetTypes":{"Creatures":{
                "CreatureSetEntries":[{"CreatureList":"all"}]
            }}}],
            "CreatureLists":[
                {"Name":"all","CreatureListEntries":[{"SubList":"young"}]},
                {"Name":"young","CreatureListEntries":[
                    {"SubList":"all"},{"Name":"North_SnowOwl_0"},{"Name":"North_Cat_1"}
                ]}
            ]
        });
        let meshes = Meshes::from([
            ("North_SnowOwl_0".into(), Some(("o_small".into(), origin()))),
            ("North_Cat_1".into(), Some(("o_other".into(), origin()))),
        ]);
        let model = |key: &str| Asset {
            id: key.into(),
            key: key.into(),
            name: key.into(),
            kind: AssetKind::Model,
            source: origin(),
            status: AssetStatus::Metadata,
            references: vec![],
            data: None,
            size_bytes: None,
        };
        let id = models::id("t_group_owl");
        let texture = Asset {
            id: "image".into(),
            source: source(SourceKind::Original, "bank.bpc", Some(REFERENCE_BUILD)),
            kind: AssetKind::BpcTexture,
            data: Some(json!({"resource_id":format!("{id:016X}"),"name":null})),
            ..model("unnamed")
        };
        (
            geo,
            meshes,
            vec![
                texture,
                model("o_small"),
                model("o_small_wings"),
                model("o_other"),
            ],
        )
    }

    #[test]
    fn only_a_unique_group_icon_can_be_shared() {
        let (geo, meshes, mut assets) = fixture();
        link(&mut assets, &origin(), &geo, &meshes);
        let mut other = assets[1].references[0].clone();
        other.target_ids = vec!["other".into()];
        assets[3].references.push(other);
        share(&mut assets, &[1, 2, 3]);
        assert!(assets[2].references.is_empty());
        share(&mut assets, &[1, 2]);
        assert_eq!(
            assets[2].references[0].evidence,
            Some(ReferenceEvidence::CreatureActorIcon)
        );
        assert_eq!(
            assets[2].references[0].target_ids,
            assets[1].references[0].target_ids
        );
        assert_eq!(assets[1].references.len(), 1);
    }

    #[test]
    fn follows_nested_lists_once_and_excludes_parts_and_companions() {
        let (geo, meshes, mut assets) = fixture();
        link(&mut assets, &origin(), &geo, &meshes);
        assert_eq!(assets[1].references.len(), 1);
        let r = &assets[1].references[0];
        assert_eq!(r.pointer, "/image/creature_set_icon");
        assert_eq!(r.evidence, Some(ReferenceEvidence::CreatureSetIcon));
        assert_eq!(r.target_ids, ["image"]);
        assert_eq!(r.target_key, assets[0].key);
        assert_eq!(
            geo.pointer(r.source.pointer.as_ref().unwrap()).unwrap(),
            &r.target_key
        );
        assert!(assets[2..].iter().all(|asset| asset.references.is_empty()));
    }

    #[test]
    fn rejects_ambiguous_lists_or_groups_and_missing_or_conflicting_textures() {
        for variant in 0..6 {
            let (mut geo, mut meshes, mut assets) = fixture();
            match variant {
                0 => geo["CreatureLists"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"Name":"young"})),
                1 => {
                    let mut group = geo["CreatureSets"][0].clone();
                    group["Icon"] = json!("t_other_owl");
                    geo["CreatureSets"].as_array_mut().unwrap().push(group);
                }
                2 => {
                    meshes.insert("north_snowowl_0".into(), None);
                }
                3 => assets.push(assets[0].clone()),
                4 => assets[0].data.as_mut().unwrap()["name"] = json!("other"),
                _ => assets[0].data = None,
            }
            link(&mut assets, &origin(), &geo, &meshes);
            assert!(
                assets.iter().all(|asset| asset.references.is_empty()),
                "{variant}"
            );
        }
    }

    #[test]
    fn portrait_requires_consistent_keys_and_exclusive_model() {
        let (_, mut meshes, mut assets) = fixture();
        let mut geo = json!({"NPCs":[{"Name":"Shop_NPC_Potter","DisplayName":"NPC_POTTER","Image":"t_group_owl"}]});
        meshes.clear();
        meshes.insert("NPC_Potter".into(), Some(("o_small".into(), origin())));
        link(&mut assets, &origin(), &geo, &meshes);
        let r = assets[1].references.pop().unwrap();
        assert_eq!(r.pointer, "/image/npc_portrait");
        assert_eq!(r.source.pointer.as_deref(), Some("/NPCs/0/Image"));
        assert_eq!(r.evidence, Some(ReferenceEvidence::NpcPortrait));
        meshes.insert("NPC_Other".into(), Some(("o_small".into(), origin())));
        link(&mut assets, &origin(), &geo, &meshes);
        meshes.remove("NPC_Other");
        geo["NPCs"][0]["Name"] = json!("Shop_NPC_Miller");
        link(&mut assets, &origin(), &geo, &meshes);
        assert!(assets[1].references.is_empty());
    }
}
