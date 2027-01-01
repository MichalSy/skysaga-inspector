//! Dieselben Schemata und Entity-Mesh-Bausteine für die Inventur und die Levelabfrage.
//! Die Inventur übergibt die bereits dekomprimierten Sektoren vor dem Verwerfen.
use super::*;
use crate::{
    bpc_appearance::{Appearances, Material, Template, material_names, surface},
    bpc_assets::{Pack, Resource},
};

#[derive(Default)]
pub(in crate::catalog) struct Bindings {
    index: Index,
    materials: Option<String>,
    templates: Vec<String>,
}

fn bank_number(path: &str) -> Option<usize> {
    let file = path
        .strip_prefix("Client/")
        .unwrap_or(path)
        .strip_prefix("Data/ResBank_")?;
    let bank = file.strip_suffix(".bpc")?;
    (bank.len() == 4).then(|| bank.parse().ok()).flatten()
}

impl Bindings {
    pub(in crate::catalog) fn schemas(&mut self, path: &str, pack: &mut Pack) {
        let Some(bank) = bank_number(path) else {
            return;
        };
        for &(_, row, name) in SCHEMAS.iter().filter(|(b, _, name)| {
            *b == bank && matches!(*name, "MaterialInfo" | "MaterialBehaviour")
        }) {
            if let Some(schema) =
                document(pack, row, 10, 65536).and_then(|b| Schema::parse(&b, name))
            {
                self.index.schemas.insert(key(name), schema);
            }
        }
    }

    pub(in crate::catalog) fn collect(&mut self, path: &str, row: usize, data: Document) {
        let Some(bank) = bank_number(path) else {
            return;
        };
        if (bank, row) == MATERIALS {
            self.materials = data
                .detailed()
                .filter(|s| s.len() <= 8 * 1024 * 1024 && sector(s, "SectorMaterials").is_some());
        } else if let Some(&(_, _, marker)) = DOCUMENTS
            .iter()
            .find(|&&(b, r, _)| b == bank && r == row && b >= 10)
            && let Some(s) = data.detailed().filter(|s| sector(s, marker).is_some())
        {
            self.templates.push(s);
        }
    }

    pub(in crate::catalog) fn resolve(
        mut self,
        banks: &crate::catalog::Banks,
        locations: &crate::catalog::Locations,
        lookup: impl Fn(u8, u64) -> Option<Resource>,
    ) -> (Appearances, Symbols) {
        let mut result = Appearances::default();
        let link = |v: &Value, kind: u8| {
            if v["kind"] != kind {
                return None;
            }
            lookup(kind, crate::bpc_assets::link_id(v["id"].as_str()?)?)
        };
        for doc in &self.templates {
            self.index.add_names(doc);
        }
        if let Some(doc) = self.materials {
            self.index.add_names(&doc);
            let definitions = definitions(&self.index, &doc, "MaterialBehaviour", &mut vec![]);
            for v in definitions {
                let Some(name) = v["node"].as_str().and_then(|s| s.strip_prefix("Material_"))
                else {
                    continue;
                };
                let (Some(table), Some(surface)) = (link(&v["m_colourLUTTexture"], 0), surface(&v))
                else {
                    continue;
                };
                result
                    .materials
                    .insert(name.to_owned(), Material { table, surface });
            }
        }
        let mut templates = BTreeMap::<String, Option<Template>>::new();
        for doc in self.templates {
            for (_, body, flag) in sectors(&doc) {
                if flag != Some(true) {
                    continue;
                }
                for v in scene_meshes(&self.index, body) {
                    let Some(actor) = link(&v["actor"], 1) else {
                        continue;
                    };
                    let Some(name) = v["node"].as_str() else {
                        continue;
                    };
                    let t = Template {
                        actor,
                        animation: v["animation_set"].as_str().map(str::to_owned),
                        materials: material_names(&v["material_info"]),
                    };
                    templates
                        .entry(name.to_owned())
                        .and_modify(|old| {
                            if old.as_ref() != Some(&t) {
                                *old = None;
                            }
                        })
                        .or_insert(Some(t));
                }
            }
        }
        let mut symbols = self.index.symbols;
        symbols.resources = Arc::new(numbered_locations(
            banks.iter().map(|(path, _)| path.as_str()),
            locations,
        ));
        result.templates = templates
            .into_iter()
            .filter_map(|(name, t)| Some((name, t?)))
            .collect();
        (result, symbols)
    }
}

// Im Modellkatalog bezeichnet die erste Zahl den Platz in der Dateiliste.
// Die Sektorverweise verwenden die Nummer im Banknamen, auch bei Lücken.
fn numbered_locations<'a>(
    paths: impl Iterator<Item = &'a str>,
    locations: &Locations,
) -> Locations {
    let numbers: Vec<_> = paths
        .map(|path| bank_number(path).filter(|&b| b < 16))
        .collect();
    let mut result = Locations::new();
    for (&(kind, id), hits) in locations {
        if !linked_kind(kind) {
            continue;
        }
        let mut rows: Vec<_> = hits
            .iter()
            .filter_map(|&(i, row)| numbers.get(i).copied().flatten().map(|b| (b, row)))
            .collect();
        if !rows.is_empty() {
            if result.len() == MAX_LINKS {
                return Locations::new();
            }
            rows.sort_unstable();
            result.insert((kind, id), rows);
        }
    }
    result
}
