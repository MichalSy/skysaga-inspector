//! Clip-Verzeichnis eines Actors (Typ 1, Build 36731).
//! Unterscheidet Posen, veränderliche Spuren und unvollständige Einträge.

use crate::bpc_crc::crc32;
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Clip {
    // Der Rohindex bleibt auch nach Gruppierung und Filterung stabil.
    pub index: usize,
    pub moving: bool,
    pub pose: bool,
    pub name: String,
    pub length: f64,
}

fn offset(bytes: &[u8]) -> Option<usize> {
    usize::try_from(u64::from_le_bytes(bytes.get(..8)?.try_into().ok()?)).ok()
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// Benannte Clips in Archiv-Reihenfolge. Ein Bereich der Länge null ist zulässig,
/// etwa bei einer einzelnen Haltung. Eine Gesamtspur bleibt nur mit eigener Bewegung.
pub fn clips(data: &[u8]) -> Option<Vec<Clip>> {
    let header = data.get(..240)?;
    let table = offset(&header[40..])?;
    let names = offset(&header[56..])?;
    let names_end = offset(&header[64..])?;
    let count = word(header, 176) as usize;
    if header[17] != 1
        || word(header, 20) as usize != data.len()
        || table < header.len()
        || !(1..=4096).contains(&count)
    {
        return None;
    }
    let entries_end = table.checked_add(count * 8)?;
    let entries = data.get(table..entries_end)?;
    let records = data.get(entries_end..names)?;
    let strings = data.get(names..names_end)?;
    let mut result = Vec::new();
    let mut next_record = 0;
    for (index, entry) in entries.as_chunks::<8>().0.iter().enumerate() {
        let start = offset(entry)?.checked_sub(entries_end)?;
        if start < next_record {
            return None;
        }
        next_record = start.checked_add(80)?;
        let record = records.get(start..next_record)?;
        let pos = word(record, 16) as usize;
        if offset(&record[72..])? != names.checked_add(pos)? {
            return None;
        }
        let name = strings.get(pos..)?;
        let end = name.iter().take(128).position(|&b| b == 0)?;
        let name = std::str::from_utf8(&name[..end]).ok()?;
        if name.is_empty()
            || name.chars().any(char::is_control)
            || crc32(name.to_ascii_lowercase().as_bytes(), 0) != word(record, 0)
        {
            return None;
        }
        let ticks = word(record, 8).checked_sub(word(record, 4))?;
        let motion = crate::bpc_tracks::motion_hint(data, index);
        let moving = motion == Some(true);
        if name != "[Entire Anim]" || (count == 1 && moving) {
            result.push(Clip {
                index,
                moving,
                pose: motion == Some(false),
                name: name.to_owned(),
                // Mit ExportedAnimInfos.Anims[].Clips[].Length abgeglichen.
                length: f64::from(ticks) / 30_720.0,
            });
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        let mut data = vec![0; 328];
        data.extend_from_slice(name.as_bytes());
        data.push(0);
        let len = data.len();
        data[17] = 1;
        data[20..24].copy_from_slice(&(len as u32).to_le_bytes());
        data[40] = 240;
        data[56..64].copy_from_slice(&328u64.to_le_bytes());
        data[64..72].copy_from_slice(&(len as u64).to_le_bytes());
        data[176] = 1;
        data[240] = 248;
        let id = crc32(name.to_ascii_lowercase().as_bytes(), 0);
        data[248..252].copy_from_slice(&id.to_le_bytes());
        data[252..256].copy_from_slice(&1024u32.to_le_bytes());
        data[256..260].copy_from_slice(&16384u32.to_le_bytes());
        data[320..328].copy_from_slice(&328u64.to_le_bytes());
        data
    }

    #[test]
    fn reads_named_clips_and_static_poses_only() {
        let mut data = fixture("Demo_Shift");
        let list = clips(&data).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Demo_Shift");
        assert_eq!(list[0].length, 0.5);
        data[256..260].copy_from_slice(&1024u32.to_le_bytes());
        assert_eq!(clips(&data).unwrap()[0].length, 0.0);
        assert!(clips(&fixture("[Entire Anim]")).unwrap().is_empty());
    }

    #[test]
    fn rejects_invalid_pointers_keys_and_time_ranges() {
        for at in [17, 20, 40, 56, 64, 176, 240, 248, 264, 320, 328] {
            let mut data = fixture("Test");
            data[at] ^= 1;
            assert!(clips(&data).is_none(), "Offset {at}");
        }
        let mut data = fixture("Test");
        data[256..260].fill(0);
        assert!(clips(&data).is_none());
        data[40..48].fill(255);
        assert!(clips(&data).is_none());
        assert!(clips(&[]).is_none());
    }
}
