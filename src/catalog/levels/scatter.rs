//! Dekodiert die beiden Phasen der ScatterAssetRuleList. Keine Simulation.
use super::{Index, format::*};
use serde_json::{Value, json};

fn count(input: &mut Tokens) -> Option<usize> {
    token(input)?.parse().ok().filter(|n: &usize| *n <= 512)
}

fn link(index: &Index, input: &mut Tokens) -> Option<Value> {
    let id = token(input)?;
    expect(input, "0")?;
    index.link(id)
}

fn swaps(index: &Index, input: &mut Tokens) -> Option<Value> {
    let mut list = Vec::new();
    for _ in 0..count(input)? {
        let fields = component(input, "MeshSwapDefinition", 0x33e3e02a)?;
        let mut values = *fields.get(&key("m_templateNode"))?;
        list.push(link(index, &mut values)?);
        if !values.is_empty() {
            return None;
        }
    }
    Some(Value::Array(list))
}

fn action(index: &Index, input: &mut Tokens, issues: &mut Vec<String>) -> Option<Value> {
    let id = hex(token(input)?)?;
    expect(input, "0x5bfe4fe0")?;
    let instance = token(input)?;
    hex(instance)?;
    let order = token(input)?.parse::<i32>().ok()?;
    for v in ["0", "0", "1", "1", "1", "0"] {
        expect(input, v)?
    }
    let mut data = block(input, 0)?;
    let version = hex(token(&mut data)?)?;
    let Some(schema) = index
        .schemas
        .get(&id)
        .filter(|s| s.version == version && s.name.starts_with("faGame_Scatter"))
    else {
        issues.push(format!(
            "Unbekanntes Scatter-Schema 0x{id:08x}, Version 0x{version:08x}"
        ));
        return Some(
            json!({"unresolved_class":format!("0x{id:08x}"),"version":format!("0x{version:08x}")}),
        );
    };
    let mut args = serde_json::Map::new();
    for (field, kind) in &schema.fields {
        let value = match (*kind, field.as_str()) {
            (36, "m_allocatedAlgorithm") => continue,
            (28, "m_meshList") => swaps(index, &mut data)?,
            (18, "m_effect") | (19, "m_meshCRC" | "m_altMeshCRC") => link(index, &mut data)?,
            (0, _) => {
                let x = token(&mut data)?.parse::<f64>().ok()?;
                if !x.is_finite() || (field.ends_with("Probability") && !(0.0..=1.0).contains(&x)) {
                    return None;
                }
                json!(x)
            }
            (1, _) => json!(match token(&mut data)? {
                "0" => false,
                "1" => true,
                _ => return None,
            }),
            (3, _) => json!(token(&mut data)?.parse::<i32>().ok()?),
            _ => return None,
        };
        args.insert(field.clone(), value);
    }
    data.is_empty().then(
        || json!({"class":schema.name,"instance":instance,"order_raw":order,"parameters":args}),
    )
}

fn actions(index: &Index, mut input: Tokens, issues: &mut Vec<String>) -> Option<Vec<Value>> {
    let n = count(&mut input)?;
    if n != 0 {
        expect(&mut input, "0")?
    }
    let mut result = Vec::new();
    for _ in 0..n {
        result.push(action(index, &mut input, issues)?)
    }
    input.is_empty().then_some(result)
}

fn group(index: &Index, fields: Fields, issues: &mut Vec<String>) -> Option<Value> {
    let &[voxel] = *fields.get(&key("m_sharedVoxelDataName"))? else {
        return None;
    };
    let defaults = actions(
        index,
        fields.get(&key("m_defaultScatterAssetPlacementRules"))?,
        issues,
    )?;
    let mut list = *fields.get(&key("m_biomeSpecificRulesList"))?;
    let mut biomes = Vec::new();
    for _ in 0..count(&mut list)? {
        let biome = component(&mut list, "VoxelBiomeScatterAssetRuleList", 0xe750b77f)?;
        let &[name] = *biome.get(&key("m_biomeName"))? else {
            return None;
        };
        let rules = actions(
            index,
            biome.get(&key("m_scatterAssetPlacementRules"))?,
            issues,
        )?;
        biomes.push(json!({"biome":index.candidate(name)?,"actions":rules}));
    }
    list.is_empty()
        .then_some(json!({"voxel":index.candidate(voxel)?,"default":defaults,"biomes":biomes}))
}

fn phase(index: &Index, mut input: Tokens, issues: &mut Vec<String>, name: &str) -> Option<Value> {
    let mut groups = Vec::new();
    for i in 0..count(&mut input)? {
        // Erst nach geklärter Außengrenze darf eine defekte Gruppe entfallen.
        let fields = component(&mut input, "VoxelScatterAssetRuleList", 0xea7962a6)?;
        if let Some(value) = group(index, fields, issues) {
            groups.push(value)
        } else {
            issues.push(format!("Ungültige Gruppe {i} in {name}"))
        }
    }
    input.is_empty().then_some(Value::Array(groups))
}

pub(super) fn read(index: &Index, text: &str, issues: &mut Vec<String>) -> Option<Value> {
    let raw = tokens(text, 16384);
    let fields = component(&mut raw.as_slice(), "ScatterAssetRuleList", 0x0ac8daf5)?;
    let mut result = json!({});
    for name in ["m_initialPlacement", "m_dynamicPlacement"] {
        if let Some(list) = fields
            .get(&key(name))
            .and_then(|v| phase(index, v, issues, name))
        {
            result[name] = list;
        } else {
            issues.push(format!("Ungültige Regelliste {name}"))
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_next_group_only_with_valid_boundary() {
        let index = Index::default();
        let list = format!(
            "2 \"VoxelScatterAssetRuleList\" 1 0x00000000 0x00000000 0xea7962a6 1 -1 \
            \"VoxelScatterAssetRuleList\" 1 0x00000000 0x00000001 0xea7962a6 10 \
            1 0x{:08x} 0x00000001 1 0x{:08x} 0 1 0x{:08x} 0 -1",
            key("m_sharedVoxelDataName"),
            key("m_defaultScatterAssetPlacementRules"),
            key("m_biomeSpecificRulesList")
        );
        let mut issues = vec![];
        let result = phase(&index, &tokens(&list, 64), &mut issues, "test").unwrap();
        assert_eq!(issues.len(), 1);
        assert_eq!(result[0]["voxel"]["crc"], "0x00000001");
        assert!(
            phase(
                &index,
                &tokens(&list.replace(" 1 -1", " 2 -1"), 64),
                &mut issues,
                "test"
            )
            .is_none()
        );
    }
    #[test]
    fn class_and_bounds() {
        let mut index = Index::default();
        index.schemas.insert(
            7,
            Schema {
                name: "faGame_ScatterExample".into(),
                version: 8,
                fields: vec![("m_spawnProbability".into(), 0)],
            },
        );
        let input = "1 0 0x00000007 0x5bfe4fe0 0x00000009 -1 0 0 1 1 1 0 2 0x00000008 0.25";
        let parse = |s: &str| actions(&index, &tokens(s, 40), &mut vec![]);
        assert_eq!(
            parse(input).unwrap()[0]["parameters"]["m_spawnProbability"],
            0.25
        );
        for bad in ["NaN", "-1", "1.01", "", "0.2 0.4"] {
            assert!(parse(&input.replace("0.25", bad)).is_none())
        }
        assert!(parse(&input.replace(" 2 ", " 3 ")).is_none());
        assert!(
            parse(&input.replace("00000008", "00000001")).unwrap()[0]
                .get("unresolved_class")
                .is_some()
        );
    }
}
