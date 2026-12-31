//! Bevy 專案：每個場景各是同一份 GLB 裡的一個 scene，相同的網格只放一次。

use crate::anim_export::{BevyOpts, HtmlOpts, Shapes};
use crate::scenes_html::{HtmlScene, HtmlScenes};
use geom::bevy_project::{BevyInput, BevyScene, bevy_project, landing, named};
use geom::glb::{GlbAnimation, GlbSceneNode, write_glb_figures};
use geom::{ExportFace, ExportItem, geom_key};
use kernel_api::GeometryKernel;
use serde_json::Value;
use std::collections::HashMap;

/// 全部場景要用的網格，相同的只留一份。
#[derive(Default)]
struct Shared {
    meshes: Vec<ExportItem>,
    faces: Vec<ExportFace>,
    /// 每個場景的網格編號 → 第幾個 `meshes`，面是第幾個 `faces`。
    maps: Vec<(Vec<usize>, usize)>,
}

impl Shared {
    fn new(scenes: &[HtmlScene]) -> Self {
        let mut out = Self::default();
        let mut known: HashMap<String, usize> = HashMap::new();
        for s in scenes {
            let one = |item: &ExportItem| {
                let key = format!("{}|{}|{:?}|{:?}", geom_key(&item.geom), item.color, item.mat, item.custom);
                *known.entry(key).or_insert_with(|| {
                    out.meshes.push(item.clone());
                    out.meshes.len() - 1
                })
            };
            let map = s.meshes.iter().map(one).collect();
            out.maps.push((map, out.faces.len()));
            out.faces.extend(s.faces.iter().cloned());
        }
        out
    }

    /// 第 `scene` 個場景的第 `mesh` 個網格在全部裡是第幾個；面接在全部的網格後面。
    fn at(&self, scene: usize, mesh: usize) -> usize {
        let (map, faces) = &self.maps[scene];
        map.get(mesh).copied().unwrap_or_else(|| self.meshes.len() + faces + mesh - map.len())
    }
}

/// 接成一份的節點與動畫。
#[derive(Default)]
struct Joined {
    nodes: Vec<GlbSceneNode>,
    animations: Vec<GlbAnimation>,
    /// 每個場景從第幾個節點開始。
    starts: Vec<usize>,
}

impl Joined {
    fn add(&mut self, scene: &HtmlScene, mesh: impl Fn(usize) -> usize) {
        let first = self.nodes.len();
        self.starts.push(first);
        self.nodes.extend(named(&scene.nodes).into_iter().map(|n| GlbSceneNode {
            parent: n.parent.map(|p| p + first),
            mesh: n.mesh.map(&mesh),
            ..n
        }));
        self.animations.extend(scene.animations.iter().cloned().map(|mut a| {
            a.channels.iter_mut().for_each(|c| c.node += first);
            a
        }));
    }
}

pub(crate) fn bevy_scenes<K: GeometryKernel + ?Sized>(
    kernel: &mut K,
    html: &HtmlOpts,
    bevy: &BevyOpts,
    scenes: &HtmlScenes,
    linear: f64,
) -> Result<Vec<u8>, String> {
    let shared = Shared::new(&scenes.list);
    let shapes = Shapes::new(kernel, &shared.meshes, &shared.faces, linear)?;
    let boxes = shapes.boxes();
    let mut joined = Joined::default();
    for (i, s) in scenes.list.iter().enumerate() {
        joined.add(s, |mesh| shared.at(i, mesh));
    }
    let items = shapes.items(&shared.meshes, &shared.faces);
    let glb = write_glb_figures(&items, &joined.nodes, &joined.animations, &[], &joined.starts, None)?;
    let entries = |i: usize, s: &HtmlScene| -> Vec<Value> {
        let own: Vec<_> = (0..s.meshes.len() + s.faces.len()).map(|mesh| boxes[shared.at(i, mesh)]).collect();
        s.entries.iter().map(|e| landing(e, &s.nodes, &own)).collect()
    };
    let list: Vec<BevyScene<'_>> = (scenes.list.iter().enumerate())
        .map(|(i, s)| BevyScene {
            id: &s.id,
            name: &s.name,
            clips: &s.animations,
            camera: s.camera.as_ref(),
            entries: entries(i, s),
            play: s.play.as_ref(),
        })
        .collect();
    bevy_project(&BevyInput {
        glb: &glb,
        title: &html.title,
        lang: html.lang,
        part: bevy.part,
        scenes: &list,
        start: scenes.start,
        source: &bevy.source,
    })
}
