//! 解說步驟的操作，並在 `info` 列出每一步的秒數與找不到的東西。

use super::anim::TargetSpec;
use super::camera::{condense, find_shot};
use super::guide_act::{ActSpec, act_of};
use super::guide_sound::{MusicSpec, set_music, voice_of};
use super::scenes;
use crate::{ApiError, Code, Paths};
use doc::Doc;
use geom::guide::{Choice, GuideStep, Next};
use geom::interact::{CameraPath, CameraShot};
use serde::Deserialize;
use serde_json::{Value, json};
use session::Command;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewSpec {
    pub pos: [f64; 3],
    pub target: [f64; 3],
    pub fov: Option<f64>,
    #[serde(default)]
    pub flat: bool,
    #[serde(default)]
    pub roll: f64,
    /// 錄下的移動；省略時，位置沒改的步驟沿用原來錄的。
    pub path: Option<CameraPath>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepSpec {
    /// 沿用原來的步驟；省略＝新的步驟。
    pub id: Option<String>,
    /// 場景 id 或名稱；省略＝目前的場景。
    pub scene: Option<String>,
    pub view: Option<ViewSpec>,
    /// 用那個場景存好的鏡頭，和 `view` 擇一。
    pub shot: Option<String>,
    pub clip: Option<String>,
    pub mark: Option<TargetSpec>,
    /// 人物要做的事。
    #[serde(default)]
    pub acts: Vec<ActSpec>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub text_en: String,
    /// 旁白的聲音檔，或原來的 id；省略＝沿用原來的，空字串＝不要。
    pub voice: Option<String>,
    pub voice_en: Option<String>,
    pub secs: Option<f64>,
    #[serde(default)]
    pub next: NextSpec,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NextSpec {
    #[default]
    Button,
    Auto,
    Mark,
    Choice(Vec<ChoiceSpec>),
    End,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChoiceSpec {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub text_en: String,
    /// 去哪一步；省略＝結束解說。
    pub to: Option<StepRef>,
}

/// 第幾步（從 1 起算）或步驟的 id。
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum StepRef {
    Number(usize),
    Id(String),
}

fn next_of(spec: &NextSpec, ids: &[String]) -> Result<Next, ApiError> {
    let to = |r: &StepRef| match r {
        StepRef::Id(id) => Ok(id.clone()),
        StepRef::Number(n) => {
            let id = n.checked_sub(1).and_then(|i| ids.get(i)).cloned();
            id.ok_or_else(|| ApiError::new(Code::NotFound, format!("沒有第 {n} 步")).with_field("to"))
        }
    };
    let choice = |c: &ChoiceSpec| {
        let to = c.to.as_ref().map(to).transpose()?;
        Ok(Choice { text: c.text.clone(), text_en: c.text_en.clone(), to })
    };
    Ok(match spec {
        NextSpec::Button => Next::Button,
        NextSpec::Auto => Next::Auto,
        NextSpec::Mark => Next::Mark,
        NextSpec::Choice(list) => Next::Choice(list.iter().map(choice).collect::<Result<_, ApiError>>()?),
        NextSpec::End => Next::End,
    })
}

fn view_of(doc: &Doc, spec: &StepSpec, scene: &str, id: &str) -> Result<Option<CameraShot>, ApiError> {
    if let Some(key) = &spec.shot {
        if spec.view.is_some() {
            return Err(ApiError::new(Code::Usage, "view 和 shot 只能給一個").with_field("shot"));
        }
        let shot = doc.scene_view(scene).and_then(|v| find_shot(&v.interact.camera.shots, key).cloned());
        let shot = shot.ok_or_else(|| ApiError::new(Code::NotFound, "那個場景沒有這個鏡頭").with_field("shot"))?;
        return Ok(Some(CameraShot { id: id.to_owned(), name: String::new(), ..shot }));
    }
    let Some(v) = &spec.view else { return Ok(None) };
    let was = doc.guide.step(id).and_then(|s| s.view.as_ref()).filter(|o| (o.pos, o.target) == (v.pos, v.target));
    Ok(Some(CameraShot {
        id: id.to_owned(),
        name: String::new(),
        pos: v.pos,
        target: v.target,
        fov: v.fov.unwrap_or(super::camera::DEFAULT_FOV),
        flat: v.flat,
        roll: v.roll,
        path: v.path.clone().or_else(|| was.and_then(|o| o.path.clone())),
    }))
}

pub fn guide_set(doc: &Doc, paths: &Paths, steps: &[StepSpec], music: Option<&MusicSpec>) -> Result<Command, ApiError> {
    let mut guide = doc.guide.clone();
    set_music(&mut guide, paths, music)?;
    let ids: Vec<String> = steps.iter().map(|s| s.id.clone().unwrap_or_else(|| doc::new_id("step"))).collect();
    let step = |(s, id): (&StepSpec, &String)| {
        let scene = match &s.scene {
            Some(key) => scenes::find(doc, key, "scene")?,
            None => doc.scenes().active().to_owned(),
        };
        let view = view_of(doc, s, &scene, id)?;
        let mark = s.mark.as_ref().map(TargetSpec::target);
        let acts = match doc.scene_view(&scene) {
            Some(view) => s.acts.iter().map(|a| act_of(doc, &view, a)).collect::<Result<_, ApiError>>()?,
            None => Vec::new(),
        };
        let was = doc.guide.step(id).cloned().unwrap_or_default();
        let voice = voice_of(&mut guide, paths, s.voice.as_deref(), was.voice)?;
        let voice_en = voice_of(&mut guide, paths, s.voice_en.as_deref(), was.voice_en)?;
        let (id, clip, next) = (id.clone(), s.clip.clone(), next_of(&s.next, &ids)?);
        let (text, text_en) = (s.text.clone(), s.text_en.clone());
        Ok(GuideStep { id, scene, view, clip, mark, acts, text, text_en, voice, voice_en, secs: s.secs, next })
    };
    let steps = steps.iter().zip(&ids).map(step).collect::<Result<_, ApiError>>()?;
    guide.steps = steps;
    Ok(Command::SetGuide { guide })
}

/// `info` 的 `guide`：每一步停幾秒、哪些東西已經不在；錄下的移動只列長度，聲音只列名稱與秒數。
pub fn guide_json(doc: &Doc) -> Value {
    let step = |s: &GuideStep| {
        let look = doc.step_look(s);
        let lost: Vec<&str> = [(look.scene_lost, "scene"), (look.clip_lost, "clip"), (look.mark_lost, "mark"), (look.act_lost, "acts"), (look.choice_lost, "choice")]
            .into_iter()
            .filter_map(|(lost, what)| lost.then_some(what))
            .collect();
        let mut out = serde_json::to_value(s).unwrap_or(Value::Null);
        if let Some(path) = s.view.as_ref().and_then(|v| v.path.as_ref()) {
            out["view"]["path"] = condense(path);
        }
        out["plays_secs"] = json!(look.secs);
        out["missing"] = json!(lost);
        out
    };
    let mut out = json!({ "steps": doc.guide.steps.iter().map(step).collect::<Vec<_>>(), "total_secs": doc.guide_secs() });
    if let Some(music) = &doc.guide.music {
        out["music"] = json!(music);
    }
    if !doc.guide.sounds.is_empty() {
        out["sounds"] = doc.guide.sounds.iter().map(|s| json!({ "id": s.id, "name": s.name, "secs": s.secs })).collect();
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::info::info_json;
    use crate::{Api, BatchOptions, Paths};
    use serde_json::{Value, json};
    use session::Session;

    #[test]
    fn 選項去指定的步驟() {
        let mut api = Api::new(Paths::unrestricted());
        let mut s = Session::default();
        let mut run = |s: &mut Session, steps: Value| api.run_batch(s, &[json!({ "op": "guide_set", "steps": steps })], &BatchOptions::default());
        let ask = json!({ "choice": [{ "text": "再看一次", "text_en": "Again", "to": 1 }, { "text": "尾聲", "to": "tail" }, { "text": "結束" }] });
        run(&mut s, json!([{ "text": "開頭", "text_en": "Start", "next": "auto" }, { "next": ask }, { "id": "tail", "next": "end" }])).unwrap();
        let guide = info_json(&s.doc, "in-memory")["guide"].clone();
        let steps = &guide["steps"];
        assert_eq!((&steps[0]["next"], &steps[2]["next"], &steps[0]["text_en"]), (&json!("auto"), &json!("end"), &json!("Start")));
        let choices = &steps[1]["next"]["choice"];
        assert_eq!((&choices[0]["to"], &choices[1]["to"]), (&steps[0]["id"], &json!("tail")));
        assert!(choices[2].get("to").is_none());
        for bad in [json!(9), json!(0), json!("沒有")] {
            assert!(run(&mut s, json!([{ "next": { "choice": [{ "text": "去", "to": bad }] } }])).is_err());
        }
        assert_eq!(s.doc.guide.steps.len(), 3);
    }

    #[test]
    fn 兩個場景排成解說步驟() {
        let mut api = Api::new(Paths::unrestricted());
        let mut s = Session::default();
        let mut run = |s: &mut Session, ops: &[Value]| api.run_batch(s, ops, &BatchOptions::default());
        run(&mut s, &[
            json!({ "op": "add_prim", "kind": "box", "as": "屋頂" }),
            json!({ "op": "interact_camera_set", "shots": [{ "name": "門口", "pos": [0, -300, 80], "target": [0, 0, 20], "roll": 5 }] }),
        ])
        .unwrap();
        let first = s.doc.scenes().active().to_owned();
        let roof = s.doc.nodes[0].id().to_owned();
        run(&mut s, &[json!({ "op": "scene_add", "name": "廚房" })]).unwrap();
        let path = json!({ "frames": [[0, 0, -90, 9, 0, 0, 0, 0], [4, 90, 0, 9, 0, 0, 0, 0]] });
        let view = |path: Value| json!({ "pos": [0, -90, 9], "target": [0, 0, 0], "path": path });
        run(&mut s, &[json!({ "op": "guide_set", "steps": [
            { "scene": first, "shot": "門口", "mark": { "id": roof }, "text": "屋頂可以掀開" },
            { "id": "st_b", "scene": "廚房", "view": view(path), "secs": 8 },
        ] })])
        .unwrap();
        let guide = info_json(&s.doc, "in-memory")["guide"].clone();
        assert_eq!(guide["steps"][0]["view"]["roll"], json!(5.0));
        assert_eq!((&guide["steps"][0]["plays_secs"], &guide["total_secs"]), (&json!(3.0), &json!(11.0)));
        assert_eq!((&guide["steps"][1]["view"]["path"]["secs"], &guide["steps"][1]["missing"]), (&json!(4.0), &json!([])));
        // 位置沒改時沿用錄好的移動
        run(&mut s, &[json!({ "op": "guide_set", "steps": [{ "id": "st_b", "view": view(Value::Null) }] })]).unwrap();
        assert!(s.doc.guide.steps[0].view.as_ref().unwrap().path.is_some());
        for bad in [
            json!({ "scene": "沒有" }),
            json!({ "shot": "沒有" }),
            json!({ "clip": "沒有" }),
            json!({ "mark": { "id": "沒有" } }),
            json!({ "text": "字".repeat(161) }),
        ] {
            assert!(run(&mut s, &[json!({ "op": "guide_set", "steps": [bad] })]).is_err());
        }
        assert_eq!(s.doc.guide.steps.len(), 1);
    }
}
