use super::*;
use AssetKind::{Animation, AudioBank, AudioEvent, Entity, Model, UiStyle};

const MAX_ROWS: usize = 20_000;
const MAX_TEXT: usize = 1024;
const MAX_REFERENCES: usize = 256;

pub(super) fn load(catalog: &mut Catalog, root: &Path) {
    for (path, parse) in [
        (
            "Bundled/36731/UIStyles.json",
            styles as fn(&mut Catalog, &Provenance, Value),
        ),
        ("Bundled/36731/WWiseCatalogue.json", audio),
    ] {
        let origin = source(SourceKind::ReferenceBundle, path, Some(REFERENCE_BUILD));
        let bytes = match read_limited(root, path, MAX_JSON) {
            Ok(bytes) => bytes,
            Err(error) => {
                note(catalog, origin, error.to_string());
                continue;
            }
        };
        match serde_json::from_slice(without_bom(&bytes)) {
            Ok(json) => parse(catalog, &origin, json),
            Err(error) => note(catalog, origin, format!("Ungültiges JSON: {error}")),
        }
    }
}

// GeoData wird vom Tabellenadapter bereits geöffnet und geparst.
pub(super) fn load_geo(catalog: &mut Catalog, origin: &Provenance, json: &mut Value) {
    let mut anim_sets = HashMap::<String, Vec<Reference>>::new();
    for (i, row) in json["ExportedEntityInfos"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_ROWS)
        .enumerate()
    {
        if let (Some(model), Some(set)) = (
            row.get("Mesh").and_then(text),
            row.get("AnimSet").and_then(text),
        ) {
            let links = anim_sets.entry(model.to_owned()).or_default();
            if links.len() < MAX_REFERENCES && !links.iter().any(|r| r.target_key == set) {
                links.push(reference(
                    origin,
                    &format!("/ExportedEntityInfos/{i}/AnimSet"),
                    Animation,
                    set.into(),
                ));
            }
        }
    }
    // Einige BPC-Actors tragen selbst die Clips. Der Export nennt dann
    // den gleichen Schlüssel als Modell und als Animationssatz.
    for (i, row) in json["ExportedAnimInfos"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_ROWS)
        .enumerate()
    {
        if let Some(key) = row.get("Name").and_then(text)
            && row
                .get("Anims")
                .and_then(Value::as_array)
                .is_some_and(|v| !v.is_empty())
        {
            let links = anim_sets.entry(key.to_owned()).or_default();
            if links.len() < MAX_REFERENCES && !links.iter().any(|r| r.target_key == key) {
                links.push(reference(
                    origin,
                    &format!("/ExportedAnimInfos/{i}/Name"),
                    Animation,
                    key.into(),
                ));
            }
        }
    }
    for (table, kind) in [
        ("ExportedMeshInfos", Model),
        ("ExportedAnimInfos", Animation),
        ("AnimatedSequences", Animation),
    ] {
        let mut rows = Rows::new(catalog, origin, table);
        let data = json.as_object_mut().and_then(|object| object.remove(table));
        let Some(Value::Array(data)) = data else {
            rows.bad_table();
            continue;
        };
        rows.check_count(data.len());
        for (index, row) in data.into_iter().take(MAX_ROWS).enumerate() {
            let row_source = rows.member(&index.to_string());
            let Some(name) = row.get("Name").and_then(text).map(str::to_owned) else {
                note(rows.catalog, row_source, "Datensatz ohne gültigen Namen");
                continue;
            };
            let references = if table == "AnimatedSequences" {
                sequence_references(rows.catalog, &row_source, &row)
            } else if kind == Model {
                anim_sets.get(&name).cloned().unwrap_or_default()
            } else {
                Vec::new()
            };
            rows.add(row_source, kind, name.clone(), name, row, references);
        }
    }
}

fn styles(catalog: &mut Catalog, origin: &Provenance, json: Value) {
    let mut rows = Rows::new(catalog, origin, "Styles");
    rows.object(json, |rows, key, row_source, row| {
        // Stil-Markup bleibt unveränderter Text und wird nicht ausgeführt.
        if row.is_string() {
            rows.add(row_source, UiStyle, key.clone(), key, row, Vec::new());
        } else {
            note(rows.catalog, row_source, "UI-Stil ist keine Zeichenkette");
        }
    });
}

fn audio(catalog: &mut Catalog, origin: &Provenance, mut json: Value) {
    let mut banks = Rows::new(catalog, origin, "bankList");
    if let Some(Value::Array(data)) = json
        .as_object_mut()
        .and_then(|object| object.remove("bankList"))
    {
        banks.check_count(data.len());
        for (index, row) in data.into_iter().take(MAX_ROWS).enumerate() {
            let key = index.to_string();
            let row_source = banks.member(&key);
            let Some(path) = text(&row).filter(|path| bank_path(path)) else {
                note(banks.catalog, row_source, "Ungültiger relativer Bankpfad");
                continue;
            };
            banks.add(
                row_source,
                AudioBank,
                key,
                path.to_owned(),
                serde_json::json!({"index": index, "path": path}),
                Vec::new(),
            );
        }
    } else {
        banks.bad_table();
    }
    let mut events = Rows::new(catalog, origin, "catalogue");
    events.object(json, |rows, key, row_source, row| {
        let valid_id = row.get("id").and_then(Value::as_str).is_some_and(|id| {
            !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) && id.parse::<u32>().is_ok()
        });
        let Some(bank) = row
            .get("bank")
            .and_then(Value::as_u64)
            .filter(|n| u32::try_from(*n).is_ok() && valid_id)
        else {
            note(
                rows.catalog,
                row_source,
                "Ungültige Wwise-Ereignis-ID oder ungültiger Bankindex",
            );
            return;
        };
        let refs = vec![reference(&row_source, "/bank", AudioBank, bank.to_string())];
        rows.add(row_source, AudioEvent, key.clone(), key, row, refs);
    });
}

fn bank_path(path: &str) -> bool {
    // Nur Metadaten, kein Zugriff auf referenzierte Bankdateien.
    !path.contains(':')
        && path
            .split(['/', '\\'])
            .all(|part| !part.trim().is_empty() && part != "." && part != "..")
}

fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| valid_key(s))
}

fn valid_key(key: &str) -> bool {
    !key.trim().is_empty() && key.len() <= MAX_TEXT && !key.chars().any(char::is_control)
}

fn sequence_references(catalog: &mut Catalog, origin: &Provenance, row: &Value) -> Vec<Reference> {
    let mut refs = Vec::new();
    let mut limited = false;
    for (field, fields) in [
        (
            "AdditionalPropData",
            &[("/EntityInLocation/Entity", Entity)][..],
        ),
        (
            "AnimationsData",
            &[
                ("/Animation/AnimInfo", Animation),
                ("/AudioEvent", AudioEvent),
            ][..],
        ),
    ] {
        let Some(values) = row.get(field).and_then(Value::as_array) else {
            continue;
        };
        limited |= values.len() > MAX_REFERENCES;
        for (i, value) in values.iter().take(MAX_REFERENCES).enumerate() {
            for &(suffix, kind) in fields {
                let Some(raw) = value
                    .pointer(suffix)
                    .filter(|v| !v.is_null() && v.as_str() != Some(""))
                else {
                    continue;
                };
                let pointer = format!("/{field}/{i}{suffix}");
                if let Some(key) = text(raw) {
                    if refs.len() < MAX_REFERENCES {
                        refs.push(reference(origin, &pointer, kind, key.into()));
                    } else {
                        limited = true;
                    }
                } else {
                    note(
                        catalog,
                        at(origin, &pointer),
                        "Ungültiger Referenzschlüssel",
                    );
                }
            }
        }
    }
    if limited {
        note(
            catalog,
            origin.clone(),
            "Referenzlimit erreicht; Rohdaten bleiben erhalten",
        );
    }
    refs
}

fn at(origin: &Provenance, suffix: &str) -> Provenance {
    Provenance {
        pointer: Some(format!(
            "{}{suffix}",
            origin.pointer.as_deref().unwrap_or_default()
        )),
        ..origin.clone()
    }
}

fn reference(
    origin: &Provenance,
    suffix: &str,
    target_kind: AssetKind,
    target_key: String,
) -> Reference {
    let source = at(origin, suffix);
    Reference {
        pointer: source.pointer.clone().unwrap_or_default(),
        source,
        target_kind,
        target_key,
        status: ReferenceStatus::Missing,
        target_ids: Vec::new(),
        evidence: None,
    }
}

struct Rows<'a> {
    catalog: &'a mut Catalog,
    origin: Provenance,
    table: &'static str,
    ids: HashMap<String, usize>,
}

impl<'a> Rows<'a> {
    fn new(catalog: &'a mut Catalog, origin: &Provenance, table: &'static str) -> Self {
        Self {
            catalog,
            origin: at(origin, &format!("/{table}")),
            table,
            ids: HashMap::new(),
        }
    }

    fn bad_table(&mut self) {
        note(
            self.catalog,
            self.origin.clone(),
            "Erwartete Tabelle fehlt oder hat eine andere Form",
        );
    }

    fn check_count(&mut self, len: usize) {
        if len > MAX_ROWS {
            note(self.catalog, self.origin.clone(), "Tabellenlimit erreicht");
        }
    }

    fn member(&self, key: &str) -> Provenance {
        at(&self.origin, &format!("/{}", escape(key)))
    }

    fn object(
        &mut self,
        mut json: Value,
        mut handle: impl FnMut(&mut Self, String, Provenance, Value),
    ) {
        let Some(Value::Object(data)) = json
            .as_object_mut()
            .and_then(|object| object.remove(self.table))
        else {
            self.bad_table();
            return;
        };
        self.check_count(data.len());
        for (key, row) in data.into_iter().take(MAX_ROWS) {
            if !valid_key(&key) {
                note(
                    self.catalog,
                    self.origin.clone(),
                    "Ungültiger Tabellenschlüssel",
                );
                continue;
            }
            let row_source = self.member(&key);
            handle(self, key, row_source, row);
        }
    }

    fn add(
        &mut self,
        source: Provenance,
        kind: AssetKind,
        key: String,
        name: String,
        row: Value,
        references: Vec<Reference>,
    ) {
        let id = unique_id(
            &mut self.ids,
            &format!("reference:{}/{}#{}", source.path, self.table, escape(&key)),
        );
        self.catalog.assets.push(Asset {
            id,
            key,
            name,
            kind,
            status: AssetStatus::Metadata,
            source,
            references,
            data: Some(row),
            size_bytes: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn catalog() -> Catalog {
        Catalog {
            build: None,
            assets: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    fn origin(path: &str) -> Provenance {
        source(SourceKind::ReferenceBundle, path, Some(REFERENCE_BUILD))
    }

    #[test]
    fn model_and_animation_keep_raw_metadata_and_provenance() {
        let mut result = catalog();
        let model = json!({
            "Name": "test/mesh~a", "Index": 8,
            "Bounds": {"Min": {"X": -1, "Y": 0, "Z": 1}, "Max": {"X": 1, "Y": 2, "Z": 3}},
            "VoxelOccupancy": [{"X": 0, "Y": -2, "Z": 1, "Value": 99}]
        });
        let mut geo = json!({
            "ExportedMeshInfos": [{"Name": false}, model, model],
            "ExportedAnimInfos": [{"Name": "test-set", "Anims": [{"Clips": [{"Name": "jump", "Length": 0.5}]}]}],
            "AnimatedSequences": [{
                "Name": "test-sequence",
                "AdditionalPropData": [{"EntityInLocation": {"Entity": "test-entity"}}],
                "AnimationsData": [{"Animation": {"AnimInfo": "test-set"}, "AudioEvent": "test-event"},
                                   {"Animation": {"AnimInfo": 9}, "AudioEvent": ""}]
            }],
            "Resources": []
        });
        load_geo(&mut result, &origin("example/geo.json"), &mut geo);
        assert_eq!(geo, json!({"Resources": []}));
        assert_eq!(result.diagnostics.len(), 2);
        assert_eq!(result.assets.len(), 4);
        let mesh = &result.assets[0];
        assert_eq!(mesh.kind, Model);
        assert_eq!(mesh.data.as_ref(), Some(&model));
        assert_eq!(mesh.source.pointer.as_deref(), Some("/ExportedMeshInfos/1"));
        assert_eq!(mesh.source.build, Some(REFERENCE_BUILD));
        assert!(mesh.id.ends_with("#test~1mesh~0a"));
        assert_ne!(mesh.id, result.assets[1].id);
        resolve(&mut result.assets);
        let refs = &result.assets[3].references;
        assert_eq!(refs.len(), 3);
        assert_eq!(refs[0].target_kind, Entity);
        assert_eq!(refs[0].target_key, "test-entity");
        assert_eq!(refs[1].status, ReferenceStatus::Resolved);
        assert_eq!(
            refs[1].pointer,
            "/AnimatedSequences/0/AnimationsData/0/Animation/AnimInfo"
        );
        assert_eq!(refs[2].target_kind, AudioEvent);
    }

    #[test]
    fn audio_keeps_ids_and_bank_positions_when_rows_fail() {
        let mut result = catalog();
        audio(
            &mut result,
            &origin("example/sound.json"),
            json!({
                "bankList": ["test.bnk", "../bad.bnk", r"language\new.bnk"],
                "catalogue": {
                    "example/a~b": {"id": "4294967295", "bank": 2},
                    "unknown_bank": {"id": "0001", "bank": 1},
                    "bad_id": {"id": "4294967296", "bank": 0},
                    "bad_bank": {"id": "12", "bank": -1}
                }
            }),
        );
        assert_eq!(result.diagnostics.len(), 3);
        assert_eq!(result.assets.len(), 4);
        resolve(&mut result.assets);
        let events: Vec<_> = result
            .assets
            .iter()
            .filter(|row| row.kind == AudioEvent)
            .collect();
        assert_eq!(
            events[0].source.pointer.as_deref(),
            Some("/catalogue/example~1a~0b")
        );
        assert_eq!(events[0].data.as_ref().unwrap()["id"], "4294967295");
        assert_eq!(events[0].references[0].status, ReferenceStatus::Resolved);
        assert_eq!(
            events[0].references[0].target_ids,
            [result.assets[1].id.clone()]
        );
        assert_eq!(events[1].references[0].status, ReferenceStatus::Missing);
    }

    #[test]
    fn ui_style_is_an_inert_string() {
        let mut result = catalog();
        let value = "<example color:blue>";
        styles(
            &mut result,
            &origin("example/styles.json"),
            json!({"Styles": {"name/one": value, "invalid": 4}}),
        );
        assert_eq!(result.diagnostics.len(), 1);
        assert_eq!(result.assets.len(), 1);
        assert_eq!(
            result.assets[0].source.pointer.as_deref(),
            Some("/Styles/name~1one")
        );
        assert_eq!(result.assets[0].data, Some(json!(value)));
    }
}
