//! 剛體物理設定（0.35.0 P2，規劃 MOTION_PHYSICS_PLAN 第 9 節）的純資料型別。
//!
//! 設定存進 `.d123`（格式版本 11）：每個實體是固定／運動學（由時間軸驅動）／
//! 動態／碰撞後動態四選一，同一物件同一時段只接受一種主要姿態來源；關節
//! （鉸鏈／滑軌）含限位與馬達，必須由使用者確認後才建立（建議關節只是
//! 候選，不自動寫入）。
//! 0.38.0 起 GUI 面板只提供重力掉落＋碰撞反彈（固定／動態／碰撞後動態、模擬時間、
//! 重力百分比、反彈係數與反彈方向）；0.39.1 起加地面（開關＋高度，預設開、
//! 高度 0＝底板格線面）與反彈速度（預設 600 mm/s），反彈方向在被喚醒／
//! 撞到地面的那一步生效，不必等速度反轉。運動學／關節等欄位保留給舊檔與
//! CLI／MCP，面板不再提供。模擬本身在 `sim` crate（Rapier），這裡不引入
//! 任何物理引擎型別。
//!
//! 單位：長度 mm、時間秒、重力 mm/s²、密度 kg/m³、質量 kg、
//! 鉸鏈限位／馬達角度用度、滑軌限位／馬達位置用 mm、速度用 度/s 或 mm/s。
//! 進引擎邊界才換成 SI（m、kg、s、rad）。

use crate::Vec3;
use crate::anim::AnimTarget;
use serde::{Deserialize, Serialize};

/// 物件在物理模擬中的角色。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyKind {
    /// 固定物件：不動（櫃體、地面、牆）。
    #[default]
    Fixed,
    /// 運動學物件：由時間軸（動畫段落）驅動，不受力影響，但會推擠動態物件。
    Kinematic,
    /// 動態剛體：受重力、碰撞、關節與馬達控制。
    Dynamic,
    /// 碰撞後動態：先停在原地不受重力，被動態／運動學物件（或已被
    /// 喚醒的同類物件）碰到後才轉為動態，受重力、碰撞與反彈方向
    /// 控制。靜置在固定地面／牆邊不會自己醒來；舊檔沒有此值，
    /// 讀入行為不變。
    WakeOnHit,
}

impl BodyKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Kinematic => "kinematic",
            Self::Dynamic => "dynamic",
            Self::WakeOnHit => "wake_on_hit",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "fixed" => Some(Self::Fixed),
            "kinematic" => Some(Self::Kinematic),
            "dynamic" => Some(Self::Dynamic),
            "wake_on_hit" => Some(Self::WakeOnHit),
            _ => None,
        }
    }
}

fn default_friction() -> f64 {
    0.5
}

/// 反彈速度預設值 mm/s：被喚醒／撞地時沿反彈方向的速度大小。
/// 推擠速度通常很小、重力又大，只改向不給速度看起來還是往下掉，
/// 所以給一個看得見的預設值；設 0 表示保留撞擊當下的速度大小。
pub const DEFAULT_BOUNCE_SPEED: f64 = 600.0;

fn default_bounce_speed() -> f64 {
    DEFAULT_BOUNCE_SPEED
}

fn is_default_bounce_speed(v: &f64) -> bool {
    *v == DEFAULT_BOUNCE_SPEED
}

/// 一個實體的物理設定。`target` 是攤平後的實體目標（節點或組裝實例）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BodySetup {
    pub target: AnimTarget,
    #[serde(default)]
    pub kind: BodyKind,
    /// 本體密度 kg/m³。質量 = 有效實體體積 × 密度；表面材質不決定密度。
    /// 動態／碰撞後動態物件缺密度又缺質量時模擬明確報錯，不猜測。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<f64>,
    /// 直接指定質量 kg（優先於密度換算；轉動慣量仍依形狀與密度分布估計）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass: Option<f64>,
    #[serde(default = "default_friction")]
    pub friction: f64,
    /// 彈性（反彈係數）0..=1。
    #[serde(default)]
    pub restitution: f64,
    /// 自訂反彈方向（世界座標，不必是單位向量；模擬時正規化，0.38.0）。
    /// `None`（舊檔預設）沿接觸法線反彈；有值時在被喚醒／撞到地面的
    /// 那一步把速度改為此方向 × `bounce_speed`（0.39.1），撞牆等
    /// 真正反彈（速度反轉）時也改向此方向、大小保留。
    /// 同一物件同時吃重力與反彈，不另設反彈距離。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounce_dir: Option<Vec3>,
    /// 反彈速度 mm/s（0.39.1）：被喚醒／撞地時沿 `bounce_dir` 的速度
    /// 大小，預設 600；0 表示保留撞擊當下的速度大小、只改方向。
    /// 沒有 `bounce_dir` 時不作用。舊檔沒有此欄位，讀入為預設值。
    #[serde(
        default = "default_bounce_speed",
        skip_serializing_if = "is_default_bounce_speed"
    )]
    pub bounce_speed: f64,
    /// 初始線速度 mm/s（世界座標）。碰撞後動態物件在被喚醒的那一步
    /// 才疊加此速度，未被碰到前停在原地。
    #[serde(default, skip_serializing_if = "is_zero3")]
    pub linvel: Vec3,
    /// 初始角速度 rad/s（世界座標）。
    #[serde(default, skip_serializing_if = "is_zero3")]
    pub angvel: Vec3,
    /// 運動學物件跟隨的動畫段落 id 或名稱；省略用目前選的段落。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
}

fn is_zero3(v: &Vec3) -> bool {
    v.iter().all(|x| *x == 0.0)
}

impl BodySetup {
    pub fn new(target: AnimTarget, kind: BodyKind) -> Self {
        Self {
            target,
            kind,
            density: None,
            mass: None,
            friction: default_friction(),
            restitution: 0.0,
            bounce_dir: None,
            bounce_speed: default_bounce_speed(),
            linvel: [0.0; 3],
            angvel: [0.0; 3],
            clip: None,
        }
    }
}

/// 關節種類：鉸鏈（繞軸旋轉）或滑軌（沿軸平移）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JointKind {
    Hinge,
    Slide,
}

impl JointKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Hinge => "hinge",
            Self::Slide => "slide",
        }
    }
}

/// 關節馬達：目標位置與／或目標速度，彈簧模型（stiffness／damping）。
/// 鉸鏈單位：度、度/s；滑軌單位：mm、mm/s。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotorSetup {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_pos: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_vel: Option<f64>,
    #[serde(default = "default_stiffness")]
    pub stiffness: f64,
    #[serde(default = "default_damping")]
    pub damping: f64,
    /// 馬達最大力（滑軌 N／鉸鏈 N·m）；省略不限。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_force: Option<f64>,
}

fn default_stiffness() -> f64 {
    100.0
}
fn default_damping() -> f64 {
    10.0
}

impl Default for MotorSetup {
    fn default() -> Self {
        Self {
            target_pos: None,
            target_vel: None,
            stiffness: default_stiffness(),
            damping: default_damping(),
            max_force: None,
        }
    }
}

/// 一個已確認的關節。`anchor`／`axis` 是世界座標（mm／單位向量）；
/// `b` 省略表示接在固定世界（隱形固定錨點）上。
/// 限位相對初始姿態量測：鉸鏈 [min,max] 度、滑軌 [min,max] mm。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JointSetup {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub kind: JointKind,
    pub a: AnimTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<AnimTarget>,
    pub anchor: Vec3,
    pub axis: Vec3,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motor: Option<MotorSetup>,
    /// 關節兩端物件之間是否仍做碰撞（預設否，避免鉸鏈處自撞）。
    #[serde(default, skip_serializing_if = "is_false")]
    pub contacts_enabled: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn default_gravity() -> Vec3 {
    [0.0, 0.0, -9810.0]
}
fn default_duration() -> f64 {
    2.0
}
fn default_dt() -> f64 {
    1.0 / 240.0
}
fn default_sample_fps() -> f64 {
    30.0
}
fn default_ground_enabled() -> bool {
    true
}
fn is_true(b: &bool) -> bool {
    *b
}
fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}

/// 整份物理設定。固定時間步長 `dt` 獨立於視口幀率；`sample_fps` 是
/// 預覽／烘焙取樣率。重跑可重現的條件（引擎版本、初始姿態、速度、重力、
/// 摩擦、彈性、關節參數、建立順序）都由這份設定與文件姿態決定，
/// `engine` 記錄上次模擬用的引擎版本字串。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhysicsSetup {
    #[serde(default = "default_gravity")]
    pub gravity: Vec3,
    #[serde(default = "default_duration")]
    pub duration: f64,
    #[serde(default = "default_dt")]
    pub dt: f64,
    #[serde(default = "default_sample_fps")]
    pub sample_fps: f64,
    /// 地面開關（0.39.1）：開啟時模擬放一面看不見的固定地面，物件
    /// 不會掉到地面以下。預設開；舊檔沒有此欄位也視為開，模擬結果
    /// 因此與舊版不同（物件停在地面上，不再掉出畫面）。
    #[serde(default = "default_ground_enabled", skip_serializing_if = "is_true")]
    pub ground_enabled: bool,
    /// 地面高度 mm（世界 Z，0.39.1）：預設 0＝底板格線面。物件中心
    /// 在 0 時會被地面頂到半徑／半高處；想讓它停在原地就把高度
    /// 設到物件底部（例如球半徑 10、中心 0，高度設 -10）。
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub ground_height: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<BodySetup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joints: Vec<JointSetup>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub engine: String,
}

impl Default for PhysicsSetup {
    fn default() -> Self {
        Self {
            gravity: default_gravity(),
            duration: default_duration(),
            dt: default_dt(),
            sample_fps: default_sample_fps(),
            ground_enabled: default_ground_enabled(),
            ground_height: 0.0,
            bodies: Vec::new(),
            joints: Vec::new(),
            engine: String::new(),
        }
    }
}

impl PhysicsSetup {
    /// 沒有任何物件／關節設定時不寫入檔案、也不升格式版本。
    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty() && self.joints.is_empty()
    }

    pub fn body(&self, target: &AnimTarget) -> Option<&BodySetup> {
        self.bodies.iter().find(|b| &b.target == target)
    }

    /// 數值檢查；錯誤訊息給使用者看。缺密度／質量在模擬時依物件回報，
    /// 這裡只擋無法求值的數值。
    pub fn validate(&self) -> Result<(), String> {
        if !self.gravity.iter().all(|v| v.is_finite()) {
            return Err("重力必須是有限數值".into());
        }
        if !(self.duration.is_finite() && self.duration > 0.0 && self.duration <= 600.0) {
            return Err("模擬時長必須大於 0 且不超過 600 秒".into());
        }
        if !(self.dt.is_finite() && self.dt >= 1.0 / 960.0 && self.dt <= 1.0 / 30.0) {
            return Err("固定步長必須在 1/960 到 1/30 秒之間".into());
        }
        if !(self.sample_fps.is_finite() && self.sample_fps > 0.0 && self.sample_fps <= 240.0) {
            return Err("取樣幀率必須大於 0 且不超過 240".into());
        }
        if !self.ground_height.is_finite() {
            return Err("地面高度必須是有限數值".into());
        }
        let mut seen: Vec<&AnimTarget> = Vec::new();
        for b in &self.bodies {
            if seen.contains(&&b.target) {
                return Err(format!(
                    "物件 {} 有重複的物理設定（同一物件只能一種角色）",
                    b.target.leaf_id()
                ));
            }
            seen.push(&b.target);
            if let Some(d) = b.density
                && !(d.is_finite() && d > 0.0)
            {
                return Err("密度必須大於 0 kg/m³".into());
            }
            if let Some(m) = b.mass
                && !(m.is_finite() && m > 0.0)
            {
                return Err("質量必須大於 0 kg".into());
            }
            if !(b.friction.is_finite() && b.friction >= 0.0) {
                return Err("摩擦係數必須是 0 或正數".into());
            }
            if !(b.restitution.is_finite() && (0.0..=1.0).contains(&b.restitution)) {
                return Err("彈性必須在 0 到 1 之間".into());
            }
            if let Some(d) = b.bounce_dir
                && !(d.iter().all(|v| v.is_finite())
                    && d.iter().map(|v| v * v).sum::<f64>() > 1e-24)
            {
                return Err("反彈方向必須是非零的有限向量".into());
            }
            if !(b.bounce_speed.is_finite() && b.bounce_speed >= 0.0) {
                return Err("反彈速度必須是 0 或正數 mm/s".into());
            }
            if !b
                .linvel
                .iter()
                .chain(b.angvel.iter())
                .all(|v| v.is_finite())
            {
                return Err("初始速度必須是有限數值".into());
            }
        }
        let mut jids: Vec<&str> = Vec::new();
        for j in &self.joints {
            if j.id.is_empty() || jids.contains(&j.id.as_str()) {
                return Err("關節 ID 空白或重複".into());
            }
            jids.push(&j.id);
            if Some(&j.a) == j.b.as_ref() {
                return Err("關節兩端不能是同一個物件".into());
            }
            if !j.anchor.iter().all(|v| v.is_finite())
                || j.axis.iter().map(|v| v * v).sum::<f64>() <= 1e-24
            {
                return Err("關節錨點／軸向無效".into());
            }
            if let Some([lo, hi]) = j.limits
                && !(lo.is_finite() && hi.is_finite() && lo <= hi)
            {
                return Err("關節限位必須是 [最小, 最大] 且最小不大於最大".into());
            }
            if let Some(m) = &j.motor {
                if m.target_pos.is_none() && m.target_vel.is_none() {
                    return Err("馬達需要目標位置或目標速度".into());
                }
                if ![m.stiffness, m.damping]
                    .iter()
                    .all(|v| v.is_finite() && *v >= 0.0)
                {
                    return Err("馬達剛性／阻尼必須是 0 或正數".into());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_setup_is_empty_and_valid() {
        let s = PhysicsSetup::default();
        assert!(s.is_empty());
        assert!(s.validate().is_ok());
        assert_eq!(s.gravity, [0.0, 0.0, -9810.0]);
    }

    #[test]
    fn validate_rejects_duplicates_and_bad_values() {
        let mut s = PhysicsSetup::default();
        s.bodies
            .push(BodySetup::new(AnimTarget::node("a"), BodyKind::Dynamic));
        s.bodies
            .push(BodySetup::new(AnimTarget::node("a"), BodyKind::Fixed));
        assert!(s.validate().is_err());
        s.bodies.pop();
        s.bodies[0].density = Some(-1.0);
        assert!(s.validate().is_err());
        s.bodies[0].density = Some(1000.0);
        assert!(s.validate().is_ok());
        s.joints.push(JointSetup {
            id: "j".into(),
            name: String::new(),
            kind: JointKind::Hinge,
            a: AnimTarget::node("a"),
            b: None,
            anchor: [0.0; 3],
            axis: [0.0; 3],
            limits: None,
            motor: None,
            contacts_enabled: false,
        });
        assert!(s.validate().is_err(), "zero axis");
    }

    #[test]
    fn setup_serde_roundtrip() {
        let mut s = PhysicsSetup::default();
        let mut b = BodySetup::new(AnimTarget::node("drawer"), BodyKind::Dynamic);
        b.density = Some(600.0);
        b.bounce_dir = Some([1.0, 0.0, 1.0]);
        s.bodies.push(b);
        s.joints.push(JointSetup {
            id: "slide1".into(),
            name: "抽屜滑軌".into(),
            kind: JointKind::Slide,
            a: AnimTarget::node("drawer"),
            b: None,
            anchor: [0.0, 0.0, 100.0],
            axis: [0.0, -1.0, 0.0],
            limits: Some([0.0, 400.0]),
            motor: None,
            contacts_enabled: false,
        });
        let text = serde_json::to_string(&s).unwrap();
        let back: PhysicsSetup = serde_json::from_str(&text).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn wake_on_hit_serde_name_and_parse() {
        // 新角色用新 serde 值；舊檔沒有 kind 時仍預設固定，行為不變。
        assert_eq!(BodyKind::WakeOnHit.name(), "wake_on_hit");
        assert_eq!(BodyKind::parse("wake_on_hit"), Some(BodyKind::WakeOnHit));
        let text = serde_json::to_string(&BodyKind::WakeOnHit).unwrap();
        assert_eq!(text, "\"wake_on_hit\"");
        let old = r#"{"bodies":[{"target":{"kind":"node","id":"ball"}}]}"#;
        let s: PhysicsSetup = serde_json::from_str(old).unwrap();
        assert_eq!(s.bodies[0].kind, BodyKind::Fixed);
    }

    #[test]
    fn ground_and_bounce_speed_default_for_old_files() {
        // 0.39.1 前的舊檔沒有地面／反彈速度欄位：地面預設開、高度 0
        // （底板格線面）、反彈速度 600；預設值不寫出，舊版程式也能讀。
        let old = r#"{"bodies":[{"target":{"kind":"node","id":"ball"},"kind":"wake_on_hit"}]}"#;
        let s: PhysicsSetup = serde_json::from_str(old).unwrap();
        assert!(s.ground_enabled);
        assert_eq!(s.ground_height, 0.0);
        assert_eq!(s.bodies[0].bounce_speed, DEFAULT_BOUNCE_SPEED);
        assert!(s.validate().is_ok());
        let text = serde_json::to_string(&s).unwrap();
        assert!(!text.contains("ground_"), "{text}");
        assert!(!text.contains("bounce_speed"), "{text}");
        // 非預設值寫出並讀回；0＝保留撞擊速度大小。
        let mut s2 = s.clone();
        s2.ground_enabled = false;
        s2.ground_height = -10.0;
        s2.bodies[0].bounce_speed = 0.0;
        let back: PhysicsSetup =
            serde_json::from_str(&serde_json::to_string(&s2).unwrap()).unwrap();
        assert_eq!(back, s2);
        // 負速度／非有限高度無效。
        let mut bad = s.clone();
        bad.bodies[0].bounce_speed = -1.0;
        assert!(bad.validate().is_err());
        bad.bodies[0].bounce_speed = 600.0;
        bad.ground_height = f64::NAN;
        assert!(bad.validate().is_err());
    }

    #[test]
    fn bounce_dir_defaults_none_for_old_files_and_skips_serializing() {
        // 0.38.0 前的舊檔沒有 bounce_dir 欄位：讀入為 None（沿接觸法線反彈），
        // 寫出時不出現該欄位，舊版程式也能讀。
        let old = r#"{"bodies":[{"target":{"kind":"node","id":"ball"},"kind":"dynamic"}]}"#;
        let s: PhysicsSetup = serde_json::from_str(old).unwrap();
        assert_eq!(s.bodies[0].bounce_dir, None);
        assert!(s.validate().is_ok());
        let text = serde_json::to_string(&s).unwrap();
        assert!(!text.contains("bounce_dir"), "{text}");
        // 零向量方向無效。
        let mut bad = s.clone();
        bad.bodies[0].bounce_dir = Some([0.0; 3]);
        assert!(bad.validate().is_err());
    }
}
