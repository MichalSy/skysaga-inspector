use super::*;

#[test]
fn materials_need_a_matching_instance_in_the_same_node() {
    let mut index = Index::default();
    index.schemas.insert(
        key("MaterialInfo"),
        Schema {
            name: "MaterialInfo".into(),
            version: 27,
            fields: vec![("m_material1".into(), 18)],
        },
    );
    register(&mut index.names, "Material_Demo");
    let header = format!(
        "0x00000007\r\n\"MaterialInfo\" 1\r\n0x00000002\r\n0x00000007\r\n0x0000001b 5 2 0x{:08x} 0x{:08x} 0 -1\r\n",
        key("m_material1"),
        key("Material_Demo")
    );
    let sample = |s: &str| material_info(&index, &format!("mesh\r\n{s}"));
    assert_eq!(
        sample(&header).unwrap()["m_material1"]["name"],
        "Material_Demo"
    );
    assert!(sample(&format!("# --------\r\n{header}")).is_none());
    assert!(sample(&format!("{header}{header}")).is_none());
    assert!(sample(&header.replacen("0x00000007", "0x00000008", 1)).is_none());
}

#[test]
fn schema_uses_checked_offsets_and_identifiers() {
    let name = "faGame_ScatterExample";
    let field = "m_density";
    let mut data = vec![0u8; 128];
    data.extend_from_slice(name.as_bytes());
    data.push(0);
    let start = data.len() as u32;
    data.extend_from_slice(field.as_bytes());
    data.push(0);
    let len = data.len() as u32;
    for (offset, n) in [
        (20, len),
        (24, 80),
        (40, 128),
        (52, key(name)),
        (56, 0x5bfe4fe0),
        (60, 42),
        (64, 1),
        (88, key(field)),
        (104, 128),
        (112, start),
    ] {
        data[offset..offset + 4].copy_from_slice(&n.to_le_bytes());
    }
    let schema = Schema::scatter(&data).unwrap();
    assert_eq!(schema.name, name);
    assert_eq!(schema.fields, [(field.to_string(), 0)]);
    for pos in [20, 24, 40, 52, 56, 64, 88, 104, 112] {
        let mut corrupted = data.clone();
        corrupted[pos..pos + 4].fill(255);
        assert!(Schema::scatter(&corrupted).is_none());
    }
    for end in 0..data.len() {
        assert!(Schema::scatter(&data[..end]).is_none())
    }
}

#[test]
fn templates_require_the_sector_flag() {
    let s = format!(
        "\"ResourceSector\" 1 0x00000000 0x00000012 0x246dbfbe 4 1 0x{:08x} 1 -1",
        key("m_allNodesAreTemplates")
    );
    assert_eq!(template_flag(&s), Some(true));
    assert_eq!(template_flag(&s.replace(" 1 -1", " 0 -1")), Some(false));
    assert_eq!(template_flag(&s.replace(" 1 -1", " 2 -1")), None);
    assert_eq!(template_flag(&s.replace("ResourceSector", "Other")), None);
    assert_eq!(vector::<3>("1.0 -2 1e-3"), Some([1., -2., 0.001]));
    assert!(vector::<3>("0 NaN 2").is_none());
    assert!(vector::<3>("0 1 2 3").is_none());
}

#[test]
fn reads_named_fields_without_assigning_wire_ids() {
    let mut index = Index::default();
    let name = "VoxelDefinition";
    index.schemas.insert(
        key(name),
        Schema {
            name: name.into(),
            version: 7,
            fields: vec![("m_example".into(), 13)],
        },
    );
    let s = format!(
        "\"VoxelDefinition\" 1 0x00000000 0x00000011 0x00000007 7 4 0x{:08x} 10 20 30 40 -1",
        key("m_example")
    );
    assert_eq!(
        definition(&index, name, &s),
        Some(json!({"m_example":[10,20,30,40]}))
    );
    for bad in [
        s.replace(" 40 ", " 256 "),
        s.replace(" 4 ", " 3 "),
        s.replace("00000007", "00000008"),
    ] {
        assert!(definition(&index, name, &bad).is_none());
    }
}

#[test]
fn quoted_tokens_and_missing_references() {
    assert_eq!(
        tokens(" 2  \0\n\"two words\" 1\r\n", 4),
        ["2", "\"two words\"", "1"]
    );
    let index = Index::default();
    assert!(index.link("0x01234567").unwrap()["name"].is_null());
    assert!(index.link("broken").is_none());
    assert!(index.resource(0, "0x1234").is_none());
}
