//! 段落時間計算：起始規則、延遲、停留、手動合併與播放模式。
//!
//! 規則（規劃 5.2 建議預設）：
//! - 第一組的原點為 0。
//! - 「接續開始」開新的一組，原點是上一組所有平行動作的最晚結束時間。
//! - 「與上一步同時開始」加入目前這一組。
//! - 每筆動作的開始時間 = 所屬組原點 + 自己的延遲。
//! - 手動合併（`Group`）的子動作在合併動作的開始時間之後，以同樣規則排程。
//! - 整段時長 = 全部動作含停留的最晚結束時間。

use super::{ActionKind, AnimAction, AnimClip, LoopMode, PlaySettings, StartRule};

/// 單筆動作的排程結果（秒）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub start: f64,
    pub end: f64,
}

impl Span {
    pub fn duration(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }

    /// 在時間 `t` 的進度（0..1，未經速度曲線）。
    pub fn progress(&self, t: f64) -> f64 {
        let d = self.end - self.start;
        if d <= 0.0 {
            return if t >= self.start { 1.0 } else { 0.0 };
        }
        ((t - self.start) / d).clamp(0.0, 1.0)
    }
}

/// 時長、延遲是否為有效值（有限、時長 > 0、延遲 >= 0）。
pub fn valid_duration(d: f64) -> bool {
    d.is_finite() && d > 0.0
}

pub fn valid_delay(d: f64) -> bool {
    d.is_finite() && d >= 0.0
}

fn clean_delay(a: &AnimAction) -> f64 {
    if valid_delay(a.delay) { a.delay } else { 0.0 }
}

/// 不含延遲的本身長度。
pub fn own_length(a: &AnimAction) -> f64 {
    match &a.kind {
        ActionKind::Group { children } => list_length(children),
        _ => {
            if valid_duration(a.duration) {
                a.duration
            } else {
                0.0
            }
        }
    }
}

/// 一串動作從 0 起排的總長度。
pub fn list_length(list: &[AnimAction]) -> f64 {
    schedule_list(list, 0.0)
        .into_iter()
        .flatten()
        .map(|s| s.end)
        .fold(0.0, f64::max)
}

/// 排程一串動作（停用的動作回傳 `None`），從 `origin` 起算。
pub fn schedule_list(list: &[AnimAction], origin: f64) -> Vec<Option<Span>> {
    let mut out = Vec::with_capacity(list.len());
    let mut group_origin = origin;
    let mut group_end = origin;
    let mut have_group = false;
    for a in list {
        if a.disabled {
            out.push(None);
            continue;
        }
        let join = have_group && a.start == super::StartRule::WithPrevious;
        if !join {
            if have_group {
                group_origin = group_end;
            }
            have_group = true;
            group_end = group_origin;
        }
        let start = group_origin + clean_delay(a);
        let end = start + own_length(a);
        group_end = group_end.max(end);
        out.push(Some(Span { start, end }));
    }
    out
}

/// 整段時長。
pub fn clip_duration(clip: &AnimClip) -> f64 {
    // 碰撞「碰到就停」停點（0.34.0 改）：只凍結停點當下進行中的片段，
    // 後續片段照原排程繼續播，整段時長不截斷（見 eval::Evaluator）。
    list_length(&clip.actions)
}

/// 把整段等比例縮放到 `new_total` 秒（改秒數變快慢，0.33.6）：
/// 每筆動作的時長與延遲（含合併子動作）同乘比例，碰撞停點也跟著縮放，
/// 動作的相對先後與比例不變。總長或目標無效時不改、回傳 false。
pub fn scale_clip_to_duration(clip: &mut AnimClip, new_total: f64) -> bool {
    let total = clip_duration(clip);
    if !valid_duration(total) || !valid_duration(new_total) {
        return false;
    }
    let k = new_total / total;
    if (k - 1.0).abs() < 1e-12 {
        return false;
    }
    fn scale_list(list: &mut [AnimAction], k: f64) {
        for a in list {
            if valid_duration(a.duration) {
                a.duration *= k;
            }
            if valid_delay(a.delay) {
                a.delay *= k;
            }
            if let Some(at) = a.stop.as_mut().and_then(|s| s.at.as_mut()) {
                *at *= k;
            }
            match &mut a.kind {
                ActionKind::Group { children } => scale_list(children, k),
                // 物理烘焙的取樣軌：鍵時刻也要同比例縮放，否則求值用
                // p*duration 查原鍵時刻，動作會提早結束或被夾在末鍵（0.38.1）。
                ActionKind::Sampled { tracks, .. } => {
                    for tr in tracks {
                        for key in &mut tr.keys {
                            if key.t.is_finite() {
                                key.t *= k;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    scale_list(&mut clip.actions, k);
    if let Some(stop) = &mut clip.play.stop_at {
        *stop *= k;
    }
    true
}

/// 把多段依清單順序合併成一段接續播放（0.38.1 匯出用）：跳過 0 秒
/// 空段落，每段第一筆動作強制「接續開始」；起始姿態取各段第一次出現
/// 的目標（後段目標從前段終點姿態接續）；碰撞停點取第一個有停點的段
/// 並加上前面段落的總長。合併段一律播一次（各段循環／往返次數不套用）。
/// 全部是空段落時回傳 `None`。
pub fn merge_clips_sequential(clips: &[AnimClip], id: &str, name: &str) -> Option<AnimClip> {
    let mut actions: Vec<AnimAction> = Vec::new();
    let mut start_poses = Vec::new();
    let mut stop_at: Option<f64> = None;
    let mut offset = 0.0;
    for clip in clips {
        let dur = clip_duration(clip);
        if dur <= 1e-9 {
            continue;
        }
        if stop_at.is_none() {
            stop_at = clip.play.stop_at.map(|s| offset + s);
        }
        for sp in &clip.start_poses {
            if !start_poses.iter().any(|s: &super::StartPose| s.target == sp.target) {
                start_poses.push(sp.clone());
            }
        }
        let mut first = true;
        for a in &clip.actions {
            let mut a = a.clone();
            if first && !a.disabled {
                a.start = StartRule::AfterPrevious;
                first = false;
            }
            actions.push(a);
        }
        offset += dur;
    }
    if actions.is_empty() || offset <= 1e-9 {
        return None;
    }
    Some(AnimClip {
        id: id.to_owned(),
        name: name.to_owned(),
        actions,
        start_poses,
        play: PlaySettings {
            loop_mode: LoopMode::Once,
            export_repeats: 1,
            stop_at,
        },
    })
}

/// 平攤後的排程：每筆葉節點動作（含合併動作內的子動作）依列表順序列出。
#[derive(Clone, Debug)]
pub struct FlatEntry<'a> {
    pub action: &'a AnimAction,
    pub span: Span,
    /// 葉節點在列表中的路徑（頂層索引, 子索引, …）。
    pub path: Vec<usize>,
    /// 外層合併動作是否反向（每層反向一次即翻轉一次）。
    pub reversed: bool,
}

/// 依列表順序平攤全部有效動作（`Group` 展開成子動作）。
pub fn flatten_schedule(clip: &AnimClip) -> Vec<FlatEntry<'_>> {
    let mut out = Vec::new();
    flatten_into(&clip.actions, 0.0, &mut Vec::new(), false, &mut out);
    out
}

fn flatten_into<'a>(
    list: &'a [AnimAction],
    origin: f64,
    path: &mut Vec<usize>,
    reversed: bool,
    out: &mut Vec<FlatEntry<'a>>,
) {
    let spans = schedule_list(list, origin);
    // 反向的合併動作：子動作的時間以合併區間鏡射，列表順序也倒過來。
    let order: Vec<usize> = if reversed {
        (0..list.len()).rev().collect()
    } else {
        (0..list.len()).collect()
    };
    let total_end = spans.iter().flatten().map(|s| s.end).fold(origin, f64::max);
    for i in order {
        let (Some(span), a) = (spans[i], &list[i]) else {
            continue;
        };
        let span = if reversed {
            Span {
                start: origin + (total_end - span.end),
                end: origin + (total_end - span.start),
            }
        } else {
            span
        };
        path.push(i);
        let rev = reversed ^ a.reversed;
        match &a.kind {
            ActionKind::Group { children } => {
                flatten_into(children, span.start, path, rev, out);
            }
            _ => out.push(FlatEntry {
                action: a,
                span,
                path: path.clone(),
                reversed: rev,
            }),
        }
        path.pop();
    }
}

/// 播放模式下，播放時間 `t` 對應的段落時間。
/// `Once` 夾在 `[0, T]`；`Loop` 取 `t mod T`（到達 T 的那一刻視為 T）；
/// `PingPong` 以 `2T` 為週期，後半段倒播。
pub fn clip_time(mode: LoopMode, total: f64, t: f64) -> f64 {
    if total <= 0.0 || !t.is_finite() {
        return 0.0;
    }
    match mode {
        LoopMode::Once => t.clamp(0.0, total),
        LoopMode::Loop => {
            if t <= 0.0 {
                0.0
            } else {
                let r = t.rem_euclid(total);
                if r == 0.0 { total } else { r }
            }
        }
        LoopMode::PingPong => {
            if t <= 0.0 {
                return 0.0;
            }
            let r = t.rem_euclid(2.0 * total);
            if r <= total { r } else { 2.0 * total - r }
        }
    }
}

/// 匯出（有限次數）的總播放長度。
pub fn export_length(mode: LoopMode, total: f64, repeats: u32) -> f64 {
    let n = repeats.max(1) as f64;
    match mode {
        LoopMode::Once => total,
        LoopMode::Loop => total * n,
        LoopMode::PingPong => 2.0 * total * n,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{AnimTarget, Easing, RefFrame, StartRule};

    fn mv(id: &str, dur: f64, start: StartRule, delay: f64) -> AnimAction {
        AnimAction {
            id: id.into(),
            name: String::new(),
            targets: vec![AnimTarget::node("a")],
            frame: RefFrame::Parent,
            kind: ActionKind::Move {
                delta: [1.0, 0.0, 0.0],
            },
            duration: dur,
            start,
            delay,
            easing: Easing::Linear,
            disabled: false,
            reversed: false,
            stop: None,
        }
    }

    #[test]
    fn plan_example_door_and_drawer() {
        // 開門 5 秒；抽屜同時開始 1 秒；下一步接續 → 第 5 秒開始。
        let list = vec![
            mv("door", 5.0, StartRule::AfterPrevious, 0.0),
            mv("drawer", 1.0, StartRule::WithPrevious, 0.0),
            mv("next", 2.0, StartRule::AfterPrevious, 0.0),
        ];
        let s = schedule_list(&list, 0.0);
        assert_eq!(s[1].unwrap().start, 0.0);
        assert_eq!(s[2].unwrap().start, 5.0);
        assert_eq!(list_length(&list), 7.0);
        // 同組延遲 1 秒 → 第 1 秒開始
        let list2 = vec![
            mv("door", 5.0, StartRule::AfterPrevious, 0.0),
            mv("drawer", 1.0, StartRule::WithPrevious, 1.0),
        ];
        assert_eq!(schedule_list(&list2, 0.0)[1].unwrap().start, 1.0);
    }

    #[test]
    fn dwell_and_group_lengths() {
        let mut dwell = mv("w", 2.0, StartRule::AfterPrevious, 0.0);
        dwell.kind = ActionKind::Dwell;
        let group = AnimAction {
            kind: ActionKind::Group {
                children: vec![
                    mv("c1", 1.0, StartRule::AfterPrevious, 0.0),
                    mv("c2", 1.5, StartRule::AfterPrevious, 0.5),
                ],
            },
            ..mv("g", 99.0, StartRule::AfterPrevious, 0.0)
        };
        let list = vec![mv("a", 1.0, StartRule::AfterPrevious, 0.0), dwell, group];
        assert!((list_length(&list) - 6.0).abs() < 1e-12);
        let clip = AnimClip {
            id: "c".into(),
            name: "c".into(),
            actions: list,
            start_poses: vec![],
            play: Default::default(),
        };
        let flat = flatten_schedule(&clip);
        // a, dwell, c1, c2
        assert_eq!(flat.len(), 4);
        assert_eq!(flat[3].span.start, 4.5);
    }

    #[test]
    fn disabled_is_skipped() {
        let mut b = mv("b", 3.0, StartRule::AfterPrevious, 0.0);
        b.disabled = true;
        let list = vec![mv("a", 1.0, StartRule::AfterPrevious, 0.0), b];
        assert_eq!(list_length(&list), 1.0);
    }

    #[test]
    fn ping_pong_time() {
        assert_eq!(clip_time(LoopMode::PingPong, 2.0, 3.0), 1.0);
        assert_eq!(clip_time(LoopMode::PingPong, 2.0, 2.0), 2.0);
        assert_eq!(clip_time(LoopMode::Loop, 2.0, 2.5), 0.5);
        assert_eq!(clip_time(LoopMode::Once, 2.0, 9.0), 2.0);
    }

    #[test]
    fn stop_at_does_not_truncate_duration() {
        let mut clip = AnimClip {
            id: "c".into(),
            name: "c".into(),
            actions: vec![mv("a", 2.0, StartRule::AfterPrevious, 0.0)],
            start_poses: vec![],
            play: Default::default(),
        };
        assert_eq!(clip_duration(&clip), 2.0);
        clip.play.stop_at = Some(0.42);
        assert_eq!(clip_duration(&clip), 2.0, "停點不截斷整段");
        clip.play.stop_at = Some(9.0);
        assert_eq!(clip_duration(&clip), 2.0, "停點超過全長不延長");
        // 多片段：停點在第一片段，後面片段的長度照算。
        clip.actions
            .push(mv("b", 2.0, StartRule::AfterPrevious, 0.0));
        clip.play.stop_at = Some(0.72);
        assert_eq!(clip_duration(&clip), 4.0);
    }

    #[test]
    fn scale_clip_changes_speed_proportionally() {
        let mut clip = AnimClip {
            id: "c".into(),
            name: "c".into(),
            actions: vec![
                mv("a", 1.0, StartRule::AfterPrevious, 0.0),
                mv("b", 2.0, StartRule::AfterPrevious, 1.0),
            ],
            start_poses: vec![],
            play: Default::default(),
        };
        assert_eq!(clip_duration(&clip), 4.0);
        assert!(scale_clip_to_duration(&mut clip, 2.0));
        assert_eq!(clip_duration(&clip), 2.0);
        assert_eq!(clip.actions[0].duration, 0.5);
        assert_eq!(clip.actions[1].delay, 0.5);
        assert!(!scale_clip_to_duration(&mut clip, 0.0));
        assert_eq!(clip_duration(&clip), 2.0);
    }

    #[test]
    fn scale_clip_scales_sampled_key_times() {
        // 物理烘焙段落改秒數（0.38.1）：取樣鍵時刻跟著等比例縮放。
        use crate::anim::{SampledKey, SampledTrack};
        let mut sampled = mv("phys", 2.0, StartRule::AfterPrevious, 0.0);
        sampled.kind = ActionKind::Sampled {
            basis: None,
            tracks: vec![SampledTrack {
                target: AnimTarget::node("a"),
                keys: vec![
                    SampledKey {
                        t: 0.0,
                        world: crate::anim::math::IDENTITY,
                    },
                    SampledKey {
                        t: 1.0,
                        world: crate::anim::math::IDENTITY,
                    },
                    SampledKey {
                        t: 2.0,
                        world: crate::anim::math::IDENTITY,
                    },
                ],
            }],
        };
        let mut clip = AnimClip {
            id: "c".into(),
            name: "c".into(),
            actions: vec![sampled],
            start_poses: vec![],
            play: Default::default(),
        };
        assert!(scale_clip_to_duration(&mut clip, 4.0));
        assert_eq!(clip_duration(&clip), 4.0);
        let ActionKind::Sampled { tracks, .. } = &clip.actions[0].kind else {
            panic!("應為 sampled");
        };
        let times: Vec<f64> = tracks[0].keys.iter().map(|k| k.t).collect();
        assert_eq!(times, vec![0.0, 2.0, 4.0]);
    }

    #[test]
    fn merge_clips_sequential_skips_empty_and_offsets_stop() {
        let mk = |id: &str, actions: Vec<AnimAction>| AnimClip {
            id: id.into(),
            name: id.into(),
            actions,
            start_poses: vec![],
            play: Default::default(),
        };
        let empty = mk("empty", vec![]);
        let phys = mk("phys", vec![mv("p", 2.0, StartRule::AfterPrevious, 0.0)]);
        let mut next = mk(
            "next",
            vec![mv("n", 2.0, StartRule::WithPrevious, 0.0)],
        );
        next.play.stop_at = Some(1.47);
        let merged =
            merge_clips_sequential(&[empty, phys, next], "seq", "全部段落接續").unwrap();
        assert_eq!(clip_duration(&merged), 4.0);
        assert_eq!(merged.actions.len(), 2);
        assert_eq!(merged.actions[1].start, StartRule::AfterPrevious);
        let stop = merged.play.stop_at.expect("合併段應保留停點");
        assert!((stop - 3.47).abs() < 1e-9, "stop_at={stop}");
        assert!(merge_clips_sequential(&[mk("e", vec![])], "s", "s").is_none());
    }
}
