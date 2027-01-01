//! Build 36731. Die fünf Plätze von Customisable Prop zeigen per CRC32 auf
//! eigene Ortsdatensätze im selben Meandros-Sektor. Mehrere Plätze dürfen
//! dasselbe Gelenk verwenden. Die Reihenfolge folgt der Referenztabelle
//! Tools/maps/make_customisations.py (ATTACHMENT_SLOTS).
use super::{Provenance, bpc_mesh, model_entities::quoted};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

const SLOTS: [&str; 5] = ["HeadTop", "HeadSides", "HeadFront", "Back", "Tail"];

pub(super) type Sockets = HashMap<u64, BTreeMap<&'static str, Socket>>;

#[derive(Serialize)]
pub(super) struct Socket {
    entity: String,
    location: String,
    index: usize,
    joint: String,
    transform: [[f32; 4]; 3],
    source: Provenance,
}

#[derive(Default)]
pub(super) struct Collector {
    sockets: Sockets,
    conflicts: HashSet<(u64, &'static str)>,
}

impl Collector {
    pub(super) fn read(
        &mut self,
        actor: u64,
        entity: &str,
        lines: std::str::Lines<'_>,
        source: &Provenance,
    ) {
        let fields: Vec<_> = lines
            .take(640)
            .take_while(|line| !line.starts_with("sector "))
            .collect();
        let Some(ids) = locations(&fields) else {
            return;
        };
        for record in fields.windows(31) {
            let Some(name) = quoted(record[0]) else {
                continue;
            };
            if record[1..4] != ["0", "0", "1"]
                || record[20] != "1"
                || !quoted(record[21]).is_some_and(|s| s.eq_ignore_ascii_case(entity))
                || record[23..27] != ["1", "1", "1", "0"]
                || record[29..31] != ["0", "0"]
            {
                continue;
            }
            let hash = crate::bpc_assets::key(name);
            let Some(i) = ids.iter().position(|&id| id == hash) else {
                continue;
            };
            let Some(joint) = quoted(record[22]) else {
                continue;
            };
            let slot = SLOTS[i];
            self.sockets
                .entry(actor)
                .or_default()
                .entry(slot)
                .and_modify(|previous| {
                    if !previous.entity.eq_ignore_ascii_case(entity)
                        || !previous.location.eq_ignore_ascii_case(name)
                        || !previous.joint.eq_ignore_ascii_case(joint)
                    {
                        self.conflicts.insert((actor, slot));
                    }
                })
                .or_insert_with(|| Socket {
                    entity: entity.to_owned(),
                    location: name.to_owned(),
                    index: i + 1,
                    joint: joint.to_owned(),
                    // +4 bis +6 sind Editor-Koordinaten. +26 = 0 bedeutet
                    // keine zusätzliche lokale Transformation am Gelenk.
                    transform: bpc_mesh::IDENTITY,
                    source: source.clone(),
                });
        }
    }

    pub(super) fn finish(mut self, actors: &HashSet<u64>) -> Sockets {
        for (actor, slot) in self.conflicts {
            if let Some(sockets) = self.sockets.get_mut(&actor) {
                sockets.remove(slot);
            }
        }
        self.sockets
            .retain(|id, sockets| actors.contains(id) && !sockets.is_empty());
        self.sockets
    }
}

// Felder ab der ersten Zeile nach dem Komponentenbezeichner.
fn locations(fields: &[&str]) -> Option<[u32; 5]> {
    let (start, stride, inner, target) = match fields.get(3)?.trim_end_matches([' ', '\0']) {
        "149" => (5, 12, 6, 11),
        "211" => (7, 18, 8, 15),
        _ => return None,
    };
    if fields.get(start - 1)? != &"5" {
        return None;
    }
    let mut ids = [0; 5];
    for i in 0..5 {
        let at = start + i * stride;
        let slot = fields.get(at..at + stride)?;
        if slot[0] != "\"Attachment Locations DTH\" 1"
            || slot[inner - 1] != "1"
            || slot[inner] != "\"Attachment Location DTH\" 1"
        {
            return None;
        }
        let id = super::meandros::hex(slot[target].strip_suffix(" 0")?)?;
        if id == 0 || ids[..i].contains(&id) {
            return None;
        }
        ids[i] = id;
    }
    Some(ids)
}
