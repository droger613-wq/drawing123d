//! Bevy 專案：每個場景各是同一份 GLB 裡的一個 scene，相同的網格只放一次。

use crate::anim_export::{BevyOpts, HtmlOpts, Shapes};
use crate::scenes_html::{HtmlScene, HtmlScenes};
use geom::bevy_project::{BevyInput, BevyScene, bevy_project, landing, named};
use geom::figure::Bounds;
use geom::glb::{GlbAnimation, GlbSceneNode, GlbSkin, write_glb_figures};
use geom::{ExportFace, ExportItem, geom_key};
use kernel_api::GeometryKernel;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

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
        for (at, s) in scenes.iter().enumerate() {
            let skins = s.acts.iter().flat_map(|a| &a.skins);
            let bent: HashSet<usize> = skins.filter_map(|k| s.nodes.get(k.node)?.mesh).collect();
            let one = |(i, item): (usize, &ExportItem)| {
                // 跟著骨頭的網格帶有骨頭的編號，不和別的共用
                let own = if bent.contains(&i) { format!("{at}/{i}") } else { String::new() };
                let key = format!("{own}|{}|{}|{:?}|{:?}|{:?}", geom_key(&item.geom), item.color, item.mat, item.custom, item.painted_as());
                *known.entry(key).or_insert_with(|| {
                    out.meshes.push(item.clone());
                    out.meshes.len() - 1
                })
            };
            let map = s.meshes.iter().enumerate().map(one).collect();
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
    skins: Vec<GlbSkin>,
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
        self.animate(first, &scene.animations);
    }

    /// 節點從第 `first` 個開始的場景的動畫。
    fn animate(&mut self, first: usize, list: &[GlbAnimation]) {
        self.animations.extend(list.iter().cloned().map(|mut a| {
            a.channels.iter_mut().for_each(|c| c.node += first);
            a
        }));
    }

    /// 人物的演出；全部場景的段落都加完才加。回傳外掛挑演法用的清單。`boxes` 是這個場景各網格的外框。
    fn act(&mut self, at: usize, scene: &HtmlScene, boxes: &[Option<Bounds>]) -> Option<Value> {
        let script = scene.acts.as_ref()?;
        let first = self.starts[at];
        let (shows, list) = script.bake(&scene.nodes, boxes);
        self.animate(first, &shows);
        self.skins.extend(script.skins.iter().cloned().map(|mut k| {
            k.node += first;
            k.joints.iter_mut().for_each(|j| *j += first);
            k
        }));
        Some(list)
    }

    /// 人物自己的動作；全部場景的演出都加完才加。回傳人物清單。
    fn motions(&mut self, at: usize, scene: &HtmlScene) -> Option<Value> {
        let (motions, list) = scene.acts.as_ref()?.motions(&scene.nodes);
        self.animate(self.starts[at], &motions);
        Some(list)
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
    let own = |(i, s): (usize, &HtmlScene)| (0..s.meshes.len() + s.faces.len()).map(|mesh| boxes[shared.at(i, mesh)]).collect();
    let own: Vec<Vec<Option<Bounds>>> = scenes.list.iter().enumerate().map(own).collect();
    let acts: Vec<Option<Value>> = scenes.list.iter().enumerate().map(|(i, s)| joined.act(i, s, &own[i])).collect();
    let figures: Vec<Option<Value>> = scenes.list.iter().enumerate().map(|(i, s)| joined.motions(i, s)).collect();
    let items = shapes.items(&shared.meshes, &shared.faces);
    let glb = write_glb_figures(&items, &joined.nodes, &joined.animations, &joined.skins, &joined.starts, None)?;
    let list: Vec<BevyScene<'_>> = (scenes.list.iter().enumerate())
        .map(|(i, s)| BevyScene {
            id: &s.id,
            name: &s.name,
            clips: &s.animations,
            camera: s.camera.as_ref(),
            entries: s.entries.iter().map(|e| landing(e, &s.nodes, &own[i])).collect(),
            play: s.play.as_ref(),
            acts: acts[i].as_ref(),
            figures: figures[i].as_ref(),
        })
        .collect();
    bevy_project(&BevyInput {
        glb: &glb,
        title: &html.title,
        lang: html.lang,
        part: bevy.part,
        scenes: &list,
        start: scenes.start,
        guide: scenes.guide.as_ref(),
        source: &bevy.source,
    })
}
