//! 建築元件：牆和樓板的參數，以及掛在牆上的門窗。
//!
//! 門窗是普通的群組，可以直接移動、複製、刪除；每個指令做完後由 `settle_openings`
//! 把它貼回牆上，並重算牆上的洞。洞只在門窗真的有變動時才重算，其他場景共用的牆不受影響。

use crate::{Doc, GroupNode, SceneNode, SolidNode, mat_to_t, new_id, t_to_mat};
use geom::MaterialSpec;
use geom::build::{Build, Cut, Opening, OpeningKind, Roof, Slab, Spot, Stairs, Wall};
use glam::{DMat4, DVec3};
use std::collections::HashMap;

/// 場景裡的一面牆。
#[derive(Clone, Debug)]
pub(super) struct Standing {
    pub(super) world: DMat4,
    pub(super) wall: Wall,
    /// 形狀還是由參數決定；被別的工具改過就不再開洞。
    pub(super) live: bool,
}

impl Standing {
    pub(super) fn same_place(&self, o: &Self) -> bool {
        let plain = |w: &Wall| Wall { cuts: Vec::new(), ..w.clone() };
        self.world.abs_diff_eq(o.world, 1e-9) && plain(&self.wall) == plain(&o.wall)
    }

    /// 門窗應該在的位置。
    fn place(&self, o: &Opening) -> Option<DMat4> {
        let half = if o.turn { DMat4::from_rotation_z(std::f64::consts::PI) } else { DMat4::IDENTITY };
        Some(self.world * self.wall.place(&o.spot)? * half)
    }
}

/// 場景裡的一塊樓板。
#[derive(Clone, Debug)]
pub(super) struct StandingSlab {
    pub(super) world: DMat4,
    pub(super) slab: Slab,
    pub(super) live: bool,
}

/// 場景裡的一座樓梯。
#[derive(Clone, Debug)]
pub(super) struct StandingStairs {
    pub(super) id: String,
    pub(super) world: DMat4,
    pub(super) stairs: Stairs,
    pub(super) live: bool,
}

/// 場景裡的一個屋頂。
#[derive(Clone, Debug)]
pub(super) struct HostedRoof {
    pub(super) id: String,
    pub(super) world: DMat4,
    pub(super) parent: DMat4,
    pub(super) roof: Roof,
    pub(super) live: bool,
}

/// 場景裡的一個門窗。
#[derive(Clone, Debug)]
struct Hung {
    id: String,
    world: DMat4,
    parent: DMat4,
    opening: Opening,
    /// 正打開編輯裡面的零件，位置照舊。
    opened: bool,
}

/// 某一刻的牆、樓板、樓梯、屋頂與門窗。
#[derive(Clone, Debug, Default)]
pub struct BuildFrames {
    pub(super) walls: HashMap<String, Standing>,
    pub(super) slabs: HashMap<String, StandingSlab>,
    pub(super) stairs: Vec<StandingStairs>,
    pub(super) roofs: Vec<HostedRoof>,
    hung: Vec<Hung>,
}

impl BuildFrames {
    fn walk(&mut self, nodes: &[SceneNode], parent: DMat4) {
        for n in nodes {
            match n {
                SceneNode::Solid(SolidNode { id, t, build: Some(b), geom, .. }) => {
                    let live = b.geom().is_ok_and(|g| g == *geom);
                    let world = parent * t_to_mat(t);
                    match b {
                        Build::Wall(wall) => {
                            self.walls.insert(id.clone(), Standing { world, wall: wall.clone(), live });
                        }
                        Build::Slab(slab) => {
                            self.slabs.insert(id.clone(), StandingSlab { world, slab: slab.clone(), live });
                        }
                        Build::Stairs(stairs) => {
                            self.stairs.push(StandingStairs { id: id.clone(), world, stairs: stairs.clone(), live });
                        }
                        Build::Roof(roof) => {
                            self.roofs.push(HostedRoof { id: id.clone(), world, parent, roof: roof.clone(), live });
                        }
                    }
                }
                SceneNode::Group(g) => {
                    let world = parent * t_to_mat(&g.t);
                    if let Some(opening) = g.opening.clone() {
                        self.hung.push(Hung { id: g.id.clone(), world, parent, opening, opened: false });
                    }
                    self.walk(&g.children, world);
                }
                _ => {}
            }
        }
    }

    fn cuts(&self, wall: &str) -> Vec<Cut> {
        let on = self.hung.iter().map(|h| &h.opening).filter(|o| o.host.as_deref() == Some(wall));
        on.map(|o| Cut { spot: o.spot, w: o.w, h: o.h }).collect()
    }

    /// 離門窗最近、放得下它的牆。
    fn closest(&self, world: DMat4, o: &Opening) -> Option<(&String, Spot)> {
        let fits = self.walls.iter().filter(|(_, w)| w.live).filter_map(|(id, w)| {
            let rel = w.world.inverse() * world;
            let upright = rel.z_axis.truncate().normalize_or_zero().dot(DVec3::Z) > 0.9;
            let (spot, far) = upright.then(|| w.wall.nearest(rel.w_axis.truncate(), o.w, o.h))??;
            Some((id, spot, far))
        });
        fits.min_by(|a, b| a.2.total_cmp(&b.2).then(a.0.cmp(b.0))).map(|(id, spot, _)| (id, spot))
    }

    /// 門窗換成新的參數；沒有要改回 `None`。
    fn settled(&self, before: &Self, h: &Hung) -> Option<Opening> {
        let mut o = h.opening.clone();
        let host = o.host.as_ref().and_then(|id| Some((id, self.walls.get(id)?)));
        if let Some((id, w)) = host {
            if !w.live {
                return None;
            }
            let stays = w.place(&o).is_some_and(|m| m.abs_diff_eq(h.world, 1e-6));
            let wall_stays = before.walls.get(id).is_some_and(|b| b.same_place(w));
            if (stays || !wall_stays)
                && let Some(spot) = w.wall.fit(&o.spot, o.w, o.h)
            {
                (o.spot, o.depth) = (spot, w.wall.t);
                return Some(o);
            }
        } else {
            let old = before.hung.iter().find(|b| b.id == h.id);
            if o.host.is_none() && old.is_some_and(|b| b.opened || b.world.abs_diff_eq(h.world, 1e-9)) {
                return None;
            }
        }
        // 被移到別的地方，或原來的牆放不下了：找最近的牆
        let frame = host.map_or(DMat4::IDENTITY, |(_, w)| w.world);
        let rel = frame.inverse() * h.world;
        // 拉大縮小門窗是改它的寬高
        let size = [rel.x_axis, rel.z_axis].map(|a| a.truncate().length()).map(|k| if (k - 1.0).abs() < 1e-6 { 1.0 } else { k });
        (o.w, o.h) = (o.w * size[0], o.h * size[1]);
        o.flip ^= rel.determinant() < 0.0;
        match self.closest(h.world, &o) {
            Some((id, spot)) if o.check().is_ok() => {
                let w = &self.walls[id];
                let along = w.world.inverse() * h.world.x_axis;
                o.turn = w.wall.place(&spot).is_some_and(|m| m.x_axis.dot(along) < 0.0);
                (o.spot, o.depth, o.host) = (spot, w.wall.t, Some(id.clone()));
                Some(o)
            }
            _ => Some(Opening { host: None, ..h.opening.clone() }),
        }
    }
}

fn name_of(kind: OpeningKind) -> (&'static str, &'static str) {
    match kind {
        OpeningKind::Door => ("panel.node.door", "門"),
        OpeningKind::Window => ("panel.node.window", "窗"),
    }
}

/// 照參數做出門窗的零件；沿用舊零件的 id 與上過的材質。
fn refill(g: &mut GroupNode, o: &Opening) {
    let parts = o.parts();
    let keep = parts.len() == g.children.len();
    let old = std::mem::take(&mut g.children);
    let mut old = old.into_iter();
    g.children = parts
        .into_iter()
        .map(|p| match old.next() {
            Some(SceneNode::Solid(s)) if keep => SceneNode::Solid(SolidNode { geom: p.geom, t: p.t, ..s }),
            _ => {
                let mat = p.glass.then(|| MaterialSpec { preset: "glass-clear".into(), overlay: false, custom: None });
                SceneNode::Solid(SolidNode {
                    id: new_id("s"),
                    name: g.name.clone(),
                    auto: None,
                    mark: Default::default(),
                    t: p.t,
                    geom: p.geom,
                    color: p.color.to_owned(),
                    mat,
                    paints: Vec::new(),
                    hidden: false,
                    holes: Vec::new(),
                    shared_holes: Vec::new(),
                    skin: None,
                    props: Vec::new(),
                    build: None,
                })
            }
        })
        .collect();
}

/// 門窗與屋頂改掛到 `wall` 對應的牆；對應不到就不掛。
pub(crate) fn rehost_openings(n: &mut SceneNode, wall: &dyn Fn(&String) -> Option<String>) {
    match n {
        SceneNode::Group(g) => {
            if let Some(o) = &mut g.opening {
                o.host = o.host.take().and_then(|h| wall(&h));
            }
            g.children.iter_mut().for_each(|c| rehost_openings(c, wall));
        }
        SceneNode::Solid(s) => {
            if let Some(Build::Roof(r)) = &mut s.build {
                r.host = r.host.take().and_then(|h| wall(&h));
            }
        }
        _ => {}
    }
}

fn has_build(n: &SceneNode) -> bool {
    match n {
        SceneNode::Solid(s) => s.build.is_some(),
        SceneNode::Group(g) => g.opening.is_some() || g.children.iter().any(has_build),
        _ => false,
    }
}

impl Doc {
    pub(crate) fn has_builds(&self) -> bool {
        self.scene_nodes().any(|nodes| nodes.iter().any(has_build))
    }

    /// 牆或樓板的參數；形狀被別的工具改過就沒有。
    pub fn live_build(&self, id: &str) -> Option<&Build> {
        let Some(SceneNode::Solid(s)) = self.find(id) else { return None };
        s.build.as_ref().filter(|b| b.geom().is_ok_and(|g| g == s.geom))
    }

    pub fn opening(&self, id: &str) -> Option<&Opening> {
        match self.find(id) {
            Some(SceneNode::Group(g)) => g.opening.as_ref(),
            _ => None,
        }
    }

    pub fn add_build(&mut self, build: Build, t: geom::Transform) -> Result<String, String> {
        let geom = build.geom()?;
        let (key, name, color) = match &build {
            Build::Wall(_) => ("panel.node.wall", "牆", "#d9d4c7"),
            Build::Slab(_) => ("panel.node.slab", "樓板", "#b9bcc0"),
            Build::Stairs(_) => ("panel.node.stairs", "樓梯", "#c8b79a"),
            Build::Roof(_) => ("panel.node.roof", "屋頂", "#9c5b4a"),
        };
        let id = self.add_auto_solid(geom, t, key, name, Some(color));
        if let Some(SceneNode::Solid(s)) = self.find_mut(&id) {
            s.build = Some(build);
        }
        Ok(id)
    }

    /// 換參數；牆上的洞由門窗決定，照舊。
    pub fn set_build(&mut self, id: &str, mut build: Build) -> Result<(), String> {
        let old = self.live_build(id).ok_or("這個物件的形狀已經不是由建築元件的參數決定")?;
        match (&mut build, old) {
            (Build::Wall(new), Build::Wall(old)) => new.cuts.clone_from(&old.cuts),
            (Build::Slab(new), Build::Slab(old)) => new.cuts.clone_from(&old.cuts),
            (new, old) if std::mem::discriminant(new) == std::mem::discriminant(old) => {}
            _ => return Err("不能換成另一種建築元件".into()),
        }
        let geom = build.geom()?;
        if let Some(SceneNode::Solid(s)) = self.find_mut(id) {
            (s.geom, s.build) = (geom, Some(build));
        }
        Ok(())
    }

    /// 在牆上放門窗。
    pub fn add_opening(&mut self, wall: &str, mut o: Opening) -> Result<String, String> {
        let frames = self.build_frames();
        let w = frames.walls.get(wall).filter(|w| w.live).ok_or("門窗要放在牆上；這個物件不是牆，或形狀已經改過")?;
        (o.host, o.depth) = (Some(wall.to_owned()), w.wall.t);
        o.check()?;
        o.spot = w.wall.fit(&o.spot, o.w, o.h).ok_or("這段牆放不下這個尺寸的門窗")?;
        let t = mat_to_t(w.place(&o).ok_or("找不到這一段牆")?);
        let (key, base) = name_of(o.kind);
        let (name, auto) = self.next_auto(key, base);
        let id = new_id("g");
        let mut g = GroupNode {
            id: id.clone(),
            name,
            auto: Some(auto),
            mark: Default::default(),
            t,
            children: Vec::new(),
            hidden: false,
            rig: None,
            opening: None,
            props: Vec::new(),
        };
        refill(&mut g, &o);
        g.opening = Some(o);
        self.nodes.push(SceneNode::Group(g));
        Ok(id)
    }

    /// 放置內建元件庫的家具（群組包住基本體零件，不改 `.d123` 格式）。
    pub fn add_component(
        &mut self,
        comp_id: &str,
        t: geom::Transform,
        label: Option<&str>,
    ) -> Result<String, String> {
        let def = geom::build::component(comp_id).ok_or("找不到這個內建元件")?;
        if matches!(def.kind, geom::build::ComponentKind::Opening { .. }) {
            return Err("門窗元件要放在牆上".into());
        }
        let base = label
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(def.default_name);
        let name = self.next_name(base);
        let id = new_id("g");
        let children = geom::build::component_parts(comp_id)
            .into_iter()
            .map(|p| {
                let mat = p.mat.map(|preset| MaterialSpec {
                    preset: preset.into(),
                    overlay: false,
                    custom: None,
                });
                SceneNode::Solid(SolidNode {
                    id: new_id("s"),
                    name: name.clone(),
                    auto: None,
                    mark: Default::default(),
                    t: p.t,
                    geom: p.geom,
                    color: p.color.to_owned(),
                    mat,
                    paints: Vec::new(),
                    hidden: false,
                    holes: Vec::new(),
                    shared_holes: Vec::new(),
                    skin: None,
                    props: Vec::new(),
                    build: None,
                })
            })
            .collect();
        self.nodes.push(SceneNode::Group(GroupNode {
            id: id.clone(),
            name,
            auto: None,
            mark: Default::default(),
            t,
            children,
            hidden: false,
            rig: None,
            opening: None,
            props: Vec::new(),
        }));
        Ok(id)
    }

    /// 改門窗的尺寸、位置或開向；掛在哪面牆照舊。
    pub fn set_opening(&mut self, id: &str, mut o: Opening) -> Result<(), String> {
        let frames = self.build_frames();
        let h = frames.hung.iter().find(|h| h.id == id && !h.opened).ok_or("這個物件不是門窗")?;
        o.kind = h.opening.kind;
        o.host.clone_from(&h.opening.host);
        o.depth = h.opening.depth;
        o.check()?;
        let mut world = h.world;
        if let Some(w) = o.host.as_ref().and_then(|w| frames.walls.get(w)).filter(|w| w.live) {
            o.spot = w.wall.fit(&o.spot, o.w, o.h).ok_or("這段牆放不下這個尺寸的門窗")?;
            world = w.place(&o).ok_or("找不到這一段牆")?;
        }
        self.put_opening(id, o, h.parent.inverse() * world);
        Ok(())
    }

    fn put_opening(&mut self, id: &str, o: Opening, at: DMat4) {
        let Some(SceneNode::Group(g)) = self.find_mut(id) else { return };
        if !t_to_mat(&g.t).abs_diff_eq(at, 1e-9) {
            g.t = mat_to_t(at);
        }
        if !g.opening.as_ref().is_some_and(|old| old.same_shape(&o)) {
            refill(g, &o);
        }
        g.opening = Some(o);
    }

    /// 掛在這些牆上、沒有收進群組的門窗；刪牆時一起刪。
    pub fn hung_on(&self, walls: &[String]) -> Vec<String> {
        let on = |n: &&SceneNode| match n {
            SceneNode::Group(g) => g.opening.as_ref().and_then(|o| o.host.as_ref()).is_some_and(|h| walls.contains(h)),
            _ => false,
        };
        self.nodes.iter().filter(on).map(|n| n.id().to_owned()).collect()
    }

    pub fn build_frames(&self) -> BuildFrames {
        let mut out = BuildFrames::default();
        out.walk(&self.nodes, DMat4::IDENTITY);
        for g in self.opened_groups() {
            if let Some(opening) = g.opening.clone() {
                let (world, parent) = (DMat4::IDENTITY, DMat4::IDENTITY);
                out.hung.push(Hung { id: g.id.clone(), world, parent, opening, opened: true });
            }
        }
        out
    }

    /// 指令做完後：門窗貼回牆上並重算牆洞，樓梯上方樓板自動開口，屋頂隨牆更新。
    pub fn settle_openings(&mut self, before: &BuildFrames) {
        let mut now = self.build_frames();
        let has_openings = !now.hung.is_empty() || !before.hung.is_empty() || now.walls.values().any(|w| !w.wall.cuts.is_empty());
        if has_openings {
            for i in 0..now.hung.len() {
                let h = &now.hung[i];
                let Some(o) = (!h.opened).then(|| now.settled(before, h)).flatten() else { continue };
                let world = o.host.as_ref().and_then(|w| now.walls[w].place(&o)).unwrap_or(h.world);
                if o != h.opening || !world.abs_diff_eq(h.world, 1e-9) {
                    let (id, at) = (h.id.clone(), h.parent.inverse() * world);
                    now.hung[i].opening = o.clone();
                    self.put_opening(&id, o, at);
                }
            }
            for (id, w) in now.walls.iter().filter(|(_, w)| w.live) {
                let cuts = now.cuts(id);
                let touched = !before.walls.contains_key(id) || cuts != before.cuts(id);
                if touched && cuts != w.wall.cuts {
                    self.recut(id, cuts);
                }
            }
        }
        crate::build_settle::settle_slab_cuts(self, before, &now);
        crate::build_settle::settle_roofs(self, before, &now);
    }

    fn recut(&mut self, id: &str, cuts: Vec<Cut>) {
        let Some(SceneNode::Solid(s)) = self.find_mut(id) else { return };
        if let Some(Build::Wall(w)) = &mut s.build {
            w.cuts = cuts;
        }
        if let Some(Ok(geom)) = s.build.as_ref().map(Build::geom) {
            s.geom = geom;
        }
    }
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
