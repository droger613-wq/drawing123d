//! 開始物理要的資料。桌面試玩直接用，匯出的 Bevy 專案存成 JSON 再讀回來。

use geom::anim::math::{self, M4};
use geom::anim::{AnimScene, AnimTarget};
use geom::{b64, hash_bytes};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sim::physics::{PhysBody, PhysJoint, PhysSettings};
use sim::{MeshShape, ShapeMode};
use std::collections::HashMap;

pub struct PhysicsData {
    pub bodies: Vec<PhysBody>,
    /// 每個 `bodies` 對應的物件。
    pub targets: Vec<AnimTarget>,
    /// 途中可能會動的，先備好形狀才不會停頓。
    pub moves: Vec<bool>,
    pub joints: Vec<PhysJoint>,
    pub settings: PhysSettings,
    /// 一打開就開始；有物理積木時由積木決定。
    pub auto: bool,
    /// 積木會問的速度與接觸，見 `Doc::logic_setup`。
    pub speeds: Vec<String>,
    pub touching: Vec<(String, String)>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    /// 相同的網格只存一份。
    meshes: Vec<Mesh>,
    bodies: Vec<Body>,
    joints: Vec<PhysJoint>,
    settings: PhysSettings,
    auto: bool,
    speeds: Vec<String>,
    touching: Vec<(String, String)>,
}

/// 點是 f32、三角形是 u32，都是 little-endian 再轉 base64。
#[derive(Serialize, Deserialize)]
struct Mesh {
    points: String,
    triangles: String,
    mode: ShapeMode,
}

#[derive(Serialize, Deserialize)]
struct Body {
    target: AnimTarget,
    mesh: usize,
    moves: bool,
    body: PhysBody,
}

impl PhysicsData {
    pub fn save(self) -> Result<Value, String> {
        let (mut meshes, mut known) = (Vec::new(), HashMap::new());
        let mut bodies = Vec::new();
        for ((mut body, target), moves) in self.bodies.into_iter().zip(self.targets).zip(self.moves) {
            let mesh = pack(&std::mem::take(&mut body.shape));
            let key = (hash_bytes(mesh.points.as_bytes()), hash_bytes(mesh.triangles.as_bytes()), mesh.mode.name());
            let mesh = *known.entry(key).or_insert_with(|| {
                meshes.push(mesh);
                meshes.len() - 1
            });
            bodies.push(Body { target, mesh, moves, body });
        }
        let Self { joints, settings, auto, speeds, touching, .. } = self;
        serde_json::to_value(Saved { meshes, bodies, joints, settings, auto, speeds, touching }).map_err(|e| e.to_string())
    }

    /// 物件連同裡面的從入口出現；接頭跟著它的第一個物件。和 `Doc::arrive` 一致。
    pub fn land(&mut self, scene: &AnimScene, target: &AnimTarget, by: &M4) {
        let mine: Vec<bool> = self.targets.iter().map(|t| scene.is_ancestor_or_self(target, t)).collect();
        for (body, _) in self.bodies.iter_mut().zip(&mine).filter(|(_, mine)| **mine) {
            body.world = math::mul(by, &body.world);
        }
        for joint in self.joints.iter_mut().filter(|j| mine.get(j.a) == Some(&true)) {
            joint.anchor_mm = math::transform_point(by, joint.anchor_mm);
            joint.axis = math::transform_vector(by, joint.axis);
        }
    }

    pub fn read(saved: &Value) -> Result<Self, String> {
        let Saved { meshes, bodies, joints, settings, auto, speeds, touching } =
            Saved::deserialize(saved).map_err(|e| e.to_string())?;
        let meshes = meshes.iter().map(unpack).collect::<Result<Vec<_>, _>>()?;
        let mut out =
            Self { bodies: Vec::new(), targets: Vec::new(), moves: Vec::new(), joints, settings, auto, speeds, touching };
        for b in bodies {
            let shape = meshes.get(b.mesh).ok_or("少了一份網格")?.clone();
            out.bodies.push(PhysBody { shape, ..b.body });
            out.targets.push(b.target);
            out.moves.push(b.moves);
        }
        Ok(out)
    }
}

fn pack(shape: &MeshShape) -> Mesh {
    let points: Vec<u8> = shape.positions.iter().flatten().flat_map(|v| (*v as f32).to_le_bytes()).collect();
    let triangles: Vec<u8> = shape.indices.iter().flatten().flat_map(|i| i.to_le_bytes()).collect();
    Mesh { points: b64::encode(&points), triangles: b64::encode(&triangles), mode: shape.mode }
}

fn unpack(mesh: &Mesh) -> Result<MeshShape, String> {
    let words = |text: &str| Ok::<_, String>(b64::decode(text)?.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect::<Vec<_>>());
    let points: Vec<f32> = words(&mesh.points)?.into_iter().map(f32::from_le_bytes).collect();
    let triangles: Vec<u32> = words(&mesh.triangles)?.into_iter().map(u32::from_le_bytes).collect();
    Ok(MeshShape::from_flat(&points, &triangles).with_mode(mesh.mode))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::physics::PhysBodyKind;

    #[test]
    fn bodies_come_back_with_their_meshes_shared() {
        let shape = MeshShape::from_flat(&[0.1, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0], &[0, 1, 2]);
        let mut at = geom::anim::math::IDENTITY;
        at[12] = 1.0 / 3.0;
        let body = PhysBody { density: Some(700.0), ..PhysBody::new(shape.clone(), at, PhysBodyKind::Dynamic) };
        let data = PhysicsData {
            bodies: vec![body.clone(), body],
            targets: vec![AnimTarget::node("s_1"), AnimTarget::instance("a_1", "i_1")],
            moves: vec![true, false],
            joints: Vec::new(),
            settings: PhysSettings { ground_height_mm: Some(0.0), ..Default::default() },
            auto: true,
            speeds: vec!["s_1".into()],
            touching: vec![("s_1".into(), String::new())],
        };
        let saved = data.save().unwrap();
        assert_eq!(saved["meshes"].as_array().unwrap().len(), 1);
        let mut back = PhysicsData::read(&serde_json::from_str(&saved.to_string()).unwrap()).unwrap();
        assert_eq!((back.bodies.len(), &back.moves[..], back.auto), (2, &[true, false][..], true));
        assert_eq!(back.targets[1], AnimTarget::instance("a_1", "i_1"));
        let b = &back.bodies[1];
        assert_eq!((b.world, b.kind, b.density), (at, PhysBodyKind::Dynamic, Some(700.0)));
        assert_eq!((&b.shape.positions, &b.shape.indices), (&shape.positions, &shape.indices));
        assert_eq!(back.settings.ground_height_mm, Some(0.0));
        back.land(&AnimScene::default(), &AnimTarget::node("s_1"), &math::translation([0.0, 7.0, 0.0]));
        assert_eq!((back.bodies[0].world[13], back.bodies[1].world[13]), (7.0, 0.0), "只有那個物件搬過去");
    }
}
