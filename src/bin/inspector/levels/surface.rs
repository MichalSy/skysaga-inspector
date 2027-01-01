//! Rekonstruktion einer Oberfläche aus den unindizierten Waldteilen.
//! Die Originalpositionen werden tetraedrisiert (Bowyer-Watson). Die
//! Normalen entscheiden über innen und außen. Nur gemeinsame Randflächen
//! bilden das Netz. Für UV-Nähte bleiben alle Originalvertices erhalten.
//! Das ist keine Dekodierung eines fehlenden BPC-Indexpuffers.
#[path = "surface/uv.rs"]
mod uv;
use skysaga_inspector::bpc_mesh::MeshData;
use std::collections::{BTreeMap, HashMap};

type V = [f64; 3];
fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[path = "surface/cells.rs"]
mod cells;

fn unit(d: V) -> Option<V> {
    let len = dot(d, d).sqrt();
    (len.is_finite() && len > 1e-14).then(|| d.map(|v| v / len))
}

#[path = "surface/fan.rs"]
mod fan;

#[derive(Clone, Copy)]
struct Triangle {
    sites: [usize; 3],
    ids: [u32; 3],

    cost: f64,
}

// Eine im Raum kurze Diagonale kann quer durch zwei UV-Inseln laufen.
// Benachbarte Dreiecke nur als Paar ändern. So bleibt der Rand geschlossen.
fn triangulate(
    faces: Vec<[usize; 3]>,
    points: &[V],
    corners: &[Vec<usize>],
    charts: &uv::Charts,
) -> Option<Vec<u32>> {
    let triangle = |sites: [usize; 3]| {
        let [a, b, c] = sites.map(|i| points[i]);
        let normal = unit(cross(sub(b, a), sub(c, a)))?;
        let (ids, cost) = charts.choose(corners, sites, normal);
        Some(Triangle { sites, ids, cost })
    };
    let mut tris = faces
        .into_iter()
        .map(triangle)
        .collect::<Option<Vec<_>>>()?;
    fan::revise(&mut tris, triangle);
    Some(tris.into_iter().flat_map(|t| t.ids).collect())
}

pub fn connect(mesh: &mut MeshData, tangents: &[[f32; 4]], labels: Option<&[u8]>) -> Option<()> {
    let v = &mesh.positions;
    let n = &mesh.normals;
    let uv = &mesh.uvs;
    if !(4..=1536).contains(&v.len()) || n.len() != v.len() || uv.len() != v.len() {
        return None;
    }
    if v.iter()
        .flatten()
        .chain(n.iter().flatten())
        .chain(uv.iter().flatten())
        .any(|c| !c.is_finite() || c.abs() > 4.)
    {
        return None;
    }
    let charts = uv::Charts::new(mesh, tangents)?;
    let mut vertex = Vec::new();
    let mut keys = HashMap::new();
    let mut corners = Vec::<Vec<usize>>::new();
    let mut points = Vec::new();
    let mut normals = Vec::new();
    for (i, p) in v.iter().enumerate() {
        let key = p.map(|x| if x == 0. { 0 } else { x.to_bits() });
        let which = *keys.entry(key).or_insert_with(|| {
            let j = points.len();
            points.push(p.map(f64::from));
            corners.push(Vec::new());
            normals.push([0.; 3]);
            j
        });
        vertex.push(which);
        if corners[which].len() >= 16 {
            return None;
        }
        corners[which].push(i);
        for j in 0..3 {
            normals[which][j] += f64::from(n[i][j]);
        }
    }
    for q in &mut normals {
        let len = dot(*q, *q).sqrt();
        if len < 0.01 {
            return None;
        }
        *q = q.map(|x| x / len);
    }
    let mut faces = Vec::new();
    let groups = if let Some(labels) = labels {
        if labels.len() != v.len() {
            return None;
        }
        let mut parts = BTreeMap::<_, Vec<_>>::new();
        for (i, samples) in corners.iter().enumerate() {
            let key = labels[samples[0]];
            if !samples.iter().all(|&j| labels[j] == key) {
                return None;
            }
            parts.entry(key).or_default().push(i);
        }
        parts.into_values().collect()
    } else {
        charts.groups(&vertex, &normals)
    };
    for piece in groups {
        let mut local = piece.iter().map(|&i| points[i]).collect();
        let orientation: Vec<_> = piece.iter().map(|&i| normals[i]).collect();
        faces.extend(
            cells::boundary(&mut local, &orientation, |tri, n| {
                charts.choose(&corners, tri.map(|v| piece[v]), n).1
            })?
            .into_iter()
            .map(|f| f.map(|i| piece[i])),
        );
    }
    mesh.indices = triangulate(faces, &points, &corners, &charts)?;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_surface_uses_only_original_positions() {
        let mut m = MeshData {
            positions: vec![[1., 1., 1.], [-1., -1., 1.], [1., -1., -1.], [-1., 1., -1.]],
            normals: vec![],
            uvs: vec![[0., 0.], [1., 0.], [0., 1.], [1., 1.]],
            indices: vec![],
        };
        m.normals = m.positions.clone();
        let original = m.positions.clone();
        let t = m
            .normals
            .iter()
            .map(|[x, y, _]| [-y, *x, 0., -1.])
            .collect::<Vec<_>>();
        connect(&mut m, &t, None).unwrap();
        assert_eq!(m.positions, original);
        assert_eq!(m.indices.len(), 12);
        for t in m.indices.as_chunks::<3>().0 {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| m.positions[i as usize].map(f64::from));
            assert!(dot(cross(sub(b, a), sub(c, a)), a) > 0.);
        }
        m.normals.fill([0.; 3]);
        assert!(connect(&mut m, &t, None).is_none());
        m.uvs.pop();
        assert!(connect(&mut m, &t, None).is_none());
    }
}
