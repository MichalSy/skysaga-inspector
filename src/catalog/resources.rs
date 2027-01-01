//! Benannte Knoten und Ressourcen aus den ausführlichen Typ-39-Sektoren.
use super::*;
use bpc_assets::{ModelIndex, TextureIndex, key, link_id};
use meandros::{Document, Fields, component, hex, tokens};
use serde_json::json;

const PROPS: [&str; 7] = [
    "m_heldProp",
    "m_pickupProp",
    "m_placedProp",
    "m_renderableNodeMale",
    "m_renderableNodeFemale",
    "m_firstPersonAlt",
    "m_thirdPersonAlt",
];

#[derive(Default)]
pub(super) struct Nodes {
    pub assets: Vec<Asset>,
}

impl Nodes {
    pub fn read(&mut self, doc: &Document, source: &Provenance) {
        if !doc.is_detailed() {
            return;
        }
        for (prefix, record) in doc.records() {
            let Some((name, body)) = node(record) else {
                continue;
            };
            let Some(first) = body
                .lines()
                .next()
                .and_then(|v| v.strip_suffix(" 1"))
                .and_then(model_entities::quoted)
            else {
                continue;
            };
            let mut data = json!({"node": name, "component": first});
            let (kind, label) = if let Some(label) = name
                .strip_prefix("Resource_")
                .or_else(|| name.strip_prefix("Voxel_"))
            {
                let input = tokens(body, 256);
                let Some(fields) = resource_fields(&input, first, &mut data) else {
                    continue;
                };
                for field in [
                    "m_name",
                    "m_nameWithNoMaterials",
                    "m_description",
                    "m_descriptionWithNoMaterials",
                    "m_lore",
                    "m_loreWithNoMaterials",
                ] {
                    if let Some(&[table, id]) = fields.get(&key(field))
                        && link_id(table).is_some_and(|v| v != 0)
                        && let Some(id) = hex(id).filter(|v| *v != 0)
                    {
                        data[field] = json!(id);
                    }
                }
                for field in ["m_icon", "m_materialMask", "m_emissiveMask"] {
                    if let Some(&[id, "7", "2"]) = fields.get(&key(field))
                        && let Some(id) = link_id(id).filter(|v| *v != 0)
                    {
                        data[field] = json!(format!("{id:016X}"));
                    }
                }
                props(&fields, &mut data);
                (AssetKind::Resource, label)
            } else {
                if first == "Equippable"
                    && let Some(fields) =
                        component(&mut tokens(body, 36).as_slice(), first, 0xec158721)
                {
                    props(&fields, &mut data);
                }
                if name.starts_with("CharAttach_")
                    && let Some(ids) = model_styles::choices(record)
                {
                    data["m_attachmentStyles"] = json!(ids);
                }
                (AssetKind::Entity, name)
            };
            let pointer = format!(
                "{}/nodes/{name}",
                source.pointer.as_deref().unwrap_or_default()
            );
            self.assets.push(Asset {
                id: format!("bpc-node:{}:{pointer}:{}", source.path, prefix.len()),
                key: label.to_owned(),
                name: label.to_owned(),
                kind,
                source: Provenance {
                    pointer: Some(pointer),
                    ..source.clone()
                },
                data: Some(data),
                status: AssetStatus::Metadata,
                references: vec![],
                size_bytes: None,
            });
        }
    }
}

fn node(record: &str) -> Option<(&str, &str)> {
    let mut body = record;
    let mut lines = std::iter::from_fn(|| {
        let (line, tail) = body.split_once('\n')?;
        body = tail;
        Some(line.trim_end_matches('\r'))
    });
    let name = model_entities::quoted(lines.next()?)?;
    if lines.next()? != "1" || lines.next()? != "0" {
        return None;
    }
    let at = match lines.next()? {
        "0" => 27,
        "1" => 30,
        _ => return None,
    };
    if lines.nth(at - 11)? != "1 64" {
        return None;
    }
    let instance = lines.nth(5)?;
    (hex(instance)? != 0 && body.lines().nth(2)? == instance).then_some((name, body))
}

fn resource_fields<'a>(
    mut rest: meandros::Tokens<'a>,
    first: &str,
    data: &mut Value,
) -> Option<Fields<'a>> {
    // Bei vier Kopfbedeckungen steht die Ausrüstung vor dem eigentlichen Körperteil.
    let name = if first == "Character Gear" {
        component(&mut rest, first, 0x339026ba)?;
        meandros::token(&mut rest)?.parse::<u32>().ok()?;
        let instance = meandros::token(&mut rest)?;
        if rest.get(3)? != &instance {
            return None;
        }
        data["component"] = json!("Character Part");
        "Character Part"
    } else {
        first
    };
    let version = match name {
        "GeoDataResource" => 0xea3a5b94,
        "Character Part" => 0x98db4c34,
        "CraftingDevice" => 0x80036d3c,
        "Job" => 0x59b2f55b,
        "VoxelDefinition" => 0xceb3dc12,
        _ => return None,
    };
    component(&mut rest, name, version)
}

fn props(fields: &Fields, data: &mut Value) {
    for name in PROPS {
        if let Some(&[node, mode]) = fields.get(&key(name))
            && mode.parse::<u32>().is_ok()
            && let Some(id) = hex(node).filter(|v| *v != 0)
        {
            data[name] = json!(id);
        }
    }
}

pub(super) fn link(assets: &mut [Asset], models: &ModelIndex, textures: &TextureIndex) {
    for i in 0..assets.len() {
        let a = &assets[i];
        if !matches!(a.kind, AssetKind::Resource | AssetKind::Entity) {
            continue;
        }
        let Some(data) = &a.data else { continue };
        let mut links = vec![];
        let mut add = |pointer: &str, index, evidence| {
            let target: &Asset = &assets[index];
            links.push(Reference {
                pointer: pointer.into(),
                source: a.source.clone(),
                target_kind: target.kind,
                target_key: target.key.clone(),
                target_ids: vec![target.id.clone()],
                status: ReferenceStatus::Resolved,
                evidence: Some(evidence),
            });
        };
        if let Some(id) = data["m_icon"].as_str().and_then(bpc_assets::hex_id)
            && let Some(Some(texture)) = textures.get(&id)
        {
            add("/image/icon", *texture, ReferenceEvidence::OriginalIcon);
        }
        if a.kind == AssetKind::Entity
            && let Some(model) = models.entity(key(&a.key))
        {
            add("/model", model, ReferenceEvidence::OriginalModel);
        }
        let mut styles = Vec::new();
        for (index, id) in rows(&data["m_attachmentStyles"]).iter().enumerate() {
            if let Some(model) = id
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .filter(|&v| v != 0)
                .and_then(|v| models.entity(v))
                && !styles.contains(&model)
            {
                styles.push(model);
                add(
                    &format!("/m_attachmentStyles/{index}"),
                    model,
                    ReferenceEvidence::OriginalModel,
                );
            }
        }
        for field in PROPS {
            if let Some(id) = data[field].as_u64().and_then(|n| u32::try_from(n).ok())
                && let Some(model) = models.entity(id)
            {
                add(
                    &format!("/{field}"),
                    model,
                    ReferenceEvidence::OriginalModel,
                );
            }
        }
        assets[i].references = links;
    }
}
