//! 建築元件的指令：草圖變成牆或樓板、改參數、在牆上放門窗。
use crate::{Command, Session};
use doc::{Doc, SceneNode, SketchNode, mat_to_t};
use geom::build::{Build, Slab, WallSpec, walls_from_lines};
use geom::sketch::outline::is_outline;
use geom::{Transform, Vec2};

pub(crate) fn is_build_command(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::BuildWalls { .. } |
        Command::BuildSlabs { .. } |
        Command::AddBuild { .. } |
        Command::SetBuild { .. } |
        Command::AddOpening { .. } |
        Command::SetOpening { .. } |
        Command::AddComponent { .. }
    )
}

impl Session {
    /// 刪牆時，掛在上面的門窗一起刪。
    pub(crate) fn with_openings(&self, mut cmd: Command) -> Command {
        if let Command::Delete { ids } | Command::Erase { ids, .. } = &mut cmd {
            let hung = self.doc.hung_on(ids);
            ids.extend(hung.into_iter().filter(|id| !ids.contains(id)).collect::<Vec<_>>());
        }
        cmd
    }

    fn source_sketch(&self, id: &str) -> Result<(&SketchNode, Transform), String> {
        let Some(SceneNode::Sketch(sk)) = self.doc.find(id) else {
            return Err("找不到指定的草圖".into());
        };
        Ok((sk, mat_to_t(self.doc.world_of(id).ok_or("無法計算草圖座標")?)))
    }

    pub(crate) fn exec_build(&mut self, cmd: Command) -> Result<String, String> {
        if self.editing_part() {
            return Err("正在編輯零件，請先完成或取消零件編輯".into());
        }
        match cmd {
            Command::BuildWalls { sketch_id, lines, spec, consume } => self.walls_from_sketch(&sketch_id, &lines, spec, consume),
            Command::BuildSlabs { sketch_id, points, t, top, consume } => self.slabs_from_sketch(&sketch_id, &points, (t, top), consume),
            Command::AddBuild { build, t } => self.build_edit("已建立建築元件", |doc| doc.add_build(*build, t).map(|id| vec![id])),
            Command::SetBuild { id, build } => self.build_edit("已更新建築元件", |doc| doc.set_build(&id, *build).map(|()| vec![id])),
            Command::AddOpening { wall, opening } => {
                self.build_edit("已在牆上放好門窗", |doc| doc.add_opening(&wall, opening).map(|id| vec![id]))
            }
            Command::SetOpening { id, opening } => self.build_edit("已更新門窗", |doc| doc.set_opening(&id, opening).map(|()| vec![id])),
            Command::AddComponent { component, t, name } => {
                self.build_edit("已放置內建元件", |doc| doc.add_component(&component, t, name.as_deref()).map(|id| vec![id]))
            }
            _ => unreachable!("exec_build 只接受分派給它的指令"),
        }
    }

    /// 改完才換上去，失敗時文件不動；回傳的物件變成選取。
    fn build_edit(&mut self, msg: &str, edit: impl FnOnce(&mut Doc) -> Result<Vec<String>, String>) -> Result<String, String> {
        let mut next = self.doc.clone();
        let made = edit(&mut next)?;
        self.history.push(&self.doc.to_data());
        self.doc = next;
        self.selection = made.into_iter().filter(|id| self.doc.get(id).is_some()).collect();
        self.dirty = true;
        Ok(msg.into())
    }

    fn walls_from_sketch(&mut self, id: &str, lines: &[String], spec: WallSpec, consume: bool) -> Result<String, String> {
        let (sk, t) = self.source_sketch(id)?;
        // 貼在面上的草圖帶著那一面的輪廓；沒指定時只用自己畫的線
        let ents: Vec<_> = sk.entities.iter().filter(|e| !lines.is_empty() || !is_outline(e)).cloned().collect();
        let walls = walls_from_lines(&ents, lines, spec)?;
        self.build_edit("已把線變成牆", |doc| {
            let made = walls.into_iter().map(|w| doc.add_build(Build::Wall(w), t.clone())).collect();
            if consume {
                doc.remove(&[id.to_owned()]);
            }
            made
        })
    }

    fn slabs_from_sketch(&mut self, id: &str, points: &[Vec2], (t, top): (f64, bool), consume: bool) -> Result<String, String> {
        let (sk, at) = self.source_sketch(id)?;
        if points.is_empty() {
            return Err("樓板要有封閉的範圍".into());
        }
        let slab = |p: &Vec2| Slab { entities: sk.profile_at(*p), point: *p, t, top, cuts: Vec::new() };
        let slabs: Vec<Slab> = points.iter().map(slab).collect();
        self.build_edit("已把封閉的範圍變成樓板", |doc| {
            let made = slabs.into_iter().map(|s| doc.add_build(Build::Slab(s), at.clone())).collect();
            if consume {
                doc.remove(&[id.to_owned()]);
            }
            made
        })
    }
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
