//! Bewegungen eines einzelnen geladenen Modells. Die Originaldaten bleiben
//! unverändert. Nur der ausgewählte Clip liegt in dekodierter Form vor.
use crate::bpc_mesh::Mount;
use crate::bpc_mesh::{FormatEntry, MeshData, VertexBuffer, transform_mesh};
use crate::bpc_skin::{self, Skin};
use crate::bpc_tracks::{Tracks, tracks};
use crate::bpc_tracks::{Transform, compose};
use std::collections::HashMap;
use std::sync::Arc;

pub(crate) fn pose_mesh(mesh: &MeshData) -> MeshData {
    MeshData {
        positions: mesh.positions.clone(),
        normals: mesh.normals.clone(),
        uvs: vec![],
        indices: vec![],
    }
}

struct Set {
    payload: Arc<[u8]>,
    skin: Option<Skin>,
}

enum Binding {
    Weighted(Skin),
    Rigid(usize, Transform),
}

impl Binding {
    fn apply(
        &self,
        world: &HashMap<usize, Transform>,
        local: &MeshData,
        mesh: &mut MeshData,
    ) -> Option<()> {
        match self {
            Self::Weighted(skin) => skin.deform(world, &mut mesh.positions, &mut mesh.normals),
            Self::Rigid(node, offset) => {
                mesh.positions.copy_from_slice(&local.positions);
                mesh.normals.copy_from_slice(&local.normals);
                transform_mesh(mesh, compose(*world.get(node)?, *offset))
            }
        }
    }
}

struct Feature {
    local: MeshData,
    bindings: HashMap<usize, Binding>,
}

pub struct Motion {
    features: Vec<Feature>,
    actor: Arc<[u8]>,
    sets: HashMap<usize, Set>,
    local: Vec<(Option<usize>, MeshData)>,
    frame: Vec<MeshData>,
    active: Option<((usize, usize), Tracks)>,
}

impl Motion {
    pub(crate) fn new(actor: Vec<u8>) -> Self {
        Self {
            actor: actor.into(),
            features: vec![],
            sets: HashMap::new(),
            local: vec![],
            frame: vec![],
            active: None,
        }
    }

    pub(crate) fn add_self(&mut self, id: usize) {
        self.sets.insert(
            id,
            Set {
                payload: self.actor.clone(),
                skin: None,
            },
        );
    }

    pub(crate) fn add_external(&mut self, id: usize, actor: Vec<u8>) {
        self.sets.insert(
            id,
            Set {
                payload: actor.into(),
                skin: None,
            },
        );
    }

    pub(crate) fn add_part(
        &mut self,
        node: Option<usize>,
        rest: MeshData,
        vertices: &VertexBuffer,
        format: &[FormatEntry],
        indices: &[u32],
    ) {
        if node.is_none() {
            for set in self.sets.values_mut() {
                set.skin = Skin::with_indices(
                    &self.actor,
                    &set.payload,
                    vertices,
                    format,
                    indices,
                    &rest.normals,
                );
            }
        }
        self.frame.push(pose_mesh(&rest));
        self.local.push((node, rest));
    }

    /// Ein direktes Anbauteil liegt im Koordinatensystem der Entität.
    /// Bei einem einzelnen beweglichen Objekt folgt es dessen Änderung
    /// gegenüber der Ausgangsmatrix. Mehrteilige Objekte besitzen dagegen
    /// keinen eindeutig zugewiesenen beweglichen Elternknoten.
    pub(crate) fn add_component(
        &mut self,
        mesh: &mut MeshData,
        transform: Transform,
        parent: Option<Transform>,
    ) -> Option<()> {
        transform_mesh(mesh, transform)?;
        let local = pose_mesh(mesh);
        let mut bindings = HashMap::new();
        if let ([(Some(node), _)], Some(parent)) = (self.local.as_slice(), parent) {
            let inverse = bpc_skin::inverse(parent)?;
            for &id in self.sets.keys().filter(|&&id| self.supports(id)) {
                bindings.insert(id, Binding::Rigid(*node, inverse));
            }
        }
        self.frame.push(pose_mesh(mesh));
        self.features.push(Feature { local, bindings });
        Some(())
    }

    /// Statische Netze folgen dem Gelenk des Platzes. Gewichtete Teile haben
    /// ihre eigene Palette und werden über Gelenknamen an dieselbe Pose gebunden.
    pub(crate) fn add_feature(
        &mut self,
        actor: &[u8],
        mount: Option<&Mount>,
        mesh: &mut MeshData,
        vertices: &VertexBuffer,
        format: &[FormatEntry],
    ) -> Option<()> {
        let local = pose_mesh(mesh);
        let bind = |target: &[u8]| {
            if let Some(mount) = mount {
                Some(Binding::Rigid(
                    bpc_skin::joint(target, &mount.joint)?,
                    mount.transform,
                ))
            } else {
                Some(Binding::Weighted(Skin::with_indices(
                    actor,
                    target,
                    vertices,
                    format,
                    &mesh.indices,
                    &local.normals,
                )?))
            }
        };
        let rest = bind(&self.actor)?;
        let mut bindings = HashMap::new();
        for (&id, set) in &self.sets {
            if self.supports(id) {
                bindings.insert(id, bind(&set.payload)?);
            }
        }
        rest.apply(&bpc_skin::rest_world(&self.actor)?, &local, mesh)?;
        self.frame.push(pose_mesh(mesh));
        self.features.push(Feature { local, bindings });
        Some(())
    }

    pub fn supports(&self, id: usize) -> bool {
        self.sets.get(&id).is_some_and(|set| {
            if self.local.iter().all(|(node, _)| node.is_some()) {
                Arc::ptr_eq(&self.actor, &set.payload)
            } else {
                self.local.len() == 1 && set.skin.is_some()
            }
        })
    }

    /// Prüft auch das konkrete Netz. Eine Bewegung des Skeletts kann nur
    /// Zubehör betreffen, das am betrachteten Modell gar nicht vorhanden ist.
    pub fn affects(&mut self, id: usize, index: usize) -> bool {
        if !self.supports(id) {
            return false;
        }
        let set = &self.sets[&id];
        let Some(clip) = tracks(&set.payload, index) else {
            return false;
        };
        let affected = if let Some(skin) = &set.skin {
            clip.affects(skin.nodes())
        } else {
            clip.affects(self.local.iter().filter_map(|(node, _)| *node))
        };
        if !affected
            && !self.features.iter().any(|f| match f.bindings.get(&id) {
                Some(Binding::Weighted(skin)) => clip.affects(skin.nodes()),
                Some(Binding::Rigid(node, _)) => clip.affects(std::iter::once(*node)),
                None => false,
            })
        {
            return false;
        }
        let frames = (clip.end - clip.start) / 1024;
        self.active = Some(((id, index), clip));
        let Some(initial) = self.sample(id, index, 0.) else {
            return false;
        };
        let start: Vec<_> = initial.iter().flat_map(|m| &m.positions).copied().collect();
        // Zuerst über die gesamte Dauer, dann auch kurze Übergänge prüfen.
        let times = [
            frames as f32 * 0.5,
            frames as f32,
            frames as f32 * 0.25,
            frames as f32 * 0.75,
        ];
        times
            .into_iter()
            .chain((1..=frames.min(30)).map(|k| k as f32))
            .any(|t| {
                self.sample(id, index, t / 30.).is_some_and(|pose| {
                    pose.iter()
                        .flat_map(|m| &m.positions)
                        .zip(&start)
                        .any(|(a, b)| (0..3).any(|j| (a[j] - b[j]).abs() > 0.0001))
                })
            })
    }

    /// Die Zeit ist relativ zum gewählten Clip. Die Schlüssel im Archiv
    /// verwenden absolute Ticks, auch bei einer Einzelpose.
    pub fn sample(&mut self, id: usize, index: usize, seconds: f32) -> Option<&[MeshData]> {
        if !seconds.is_finite() || !self.supports(id) {
            return None;
        }
        let set = self.sets.get(&id)?;
        if self.active.as_ref().map(|(key, _)| *key) != Some((id, index)) {
            self.active = Some(((id, index), tracks(&set.payload, index)?));
        }
        let (_, clip) = self.active.as_ref()?;
        let ticks =
            (clip.start as f32 + seconds * 30_720.).clamp(clip.start as f32, clip.end as f32);
        let world = clip.world(ticks)?;
        if let Some(skin) = &set.skin {
            let frame = self.frame.first_mut()?;
            skin.deform(&world, &mut frame.positions, &mut frame.normals)?;
        } else {
            for ((node, rest), frame) in self.local.iter().zip(&mut self.frame) {
                let transform = *world.get(&(*node)?)?;
                frame.positions.copy_from_slice(&rest.positions);
                frame.normals.copy_from_slice(&rest.normals);
                transform_mesh(frame, transform)?;
            }
        }
        for (f, frame) in self
            .features
            .iter()
            .zip(&mut self.frame[self.local.len()..])
        {
            if let Some(binding) = f.bindings.get(&id) {
                binding.apply(&world, &f.local, frame)?;
            }
        }
        Some(&self.frame)
    }
}
