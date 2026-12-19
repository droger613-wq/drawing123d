//! 螺紋牙型、牙距預設表與 HoleSpec（共用孔規格定義）。
use serde::{Deserialize, Serialize};
use crate::{HoleCountersink, is_false};

/// 螺紋牙型：實體螺紋（外螺紋）與螺紋孔（內螺紋牙溝）共用。
/// `Triangle` 是 60° 三角牙（公制 M／UNC／UNF），`Trapezoid`
/// 是 30° 梯形牙（Tr）。存進 `HoleSpec.profile` 時序列化為
/// `"triangle"`／`"trapezoid"`；舊檔沒有此欄位＝三角牙（見
/// `HoleSpec::effective_profile`，標示是 Tr 預設時推導梯形牙）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThreadProfile {
    #[default]
    Triangle,
    Trapezoid,
}

impl ThreadProfile {
    /// 實體螺紋 Thread prim 的 `profile` 參數值（0 三角／1 梯形）。
    pub fn external_param(self) -> f64 {
        match self {
            Self::Triangle => 0.0,
            Self::Trapezoid => 1.0,
        }
    }

    /// 內螺紋牙溝刀具 Thread prim 的 `profile` 參數值
    /// （2 三角牙溝／3 梯形牙溝，見 cadrum `internal_thread_cutter`）。
    pub fn internal_param(self) -> f64 {
        match self {
            Self::Triangle => 2.0,
            Self::Trapezoid => 3.0,
        }
    }

    /// CLI／automation 用的名稱（`"triangle"`／`"trapezoid"`）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Triangle => "triangle",
            Self::Trapezoid => "trapezoid",
        }
    }

    /// 由 CLI／automation 名稱解析；不認得回 `None`。
    pub fn from_str_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "triangle" => Some(Self::Triangle),
            "trapezoid" => Some(Self::Trapezoid),
            _ => None,
        }
    }
}

/// 內建螺紋規格：螺紋孔與實體螺紋共用同一份預設表
/// （`THREAD_PRESETS`），兩邊下拉項目一致。`nominal_diameter`
/// 是公稱徑（實體螺紋的外徑、螺孔牙溝切到的大徑），
/// `tap_drill_diameter` 是螺孔攻牙底孔徑（內螺紋小徑）建議值，
/// 選規格時自動帶入孔徑與螺距，使用者可再改孔徑。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThreadPreset {
    /// 規格代號，例如 `M6`、`Tr12`、`#8-32`、`1/4-20`
    /// （CLI `preset` 與查表用，大小寫不敏感）。
    pub designation: &'static str,
    /// 下拉顯示與螺孔標示用的完整名稱，例如 `M6 × 1.0`、
    /// `Tr12 × 3`、`#8-32 UNC (4.17mm)`。兩邊下拉共用此字串。
    pub label: &'static str,
    /// 螺紋公稱直徑（mm）：實體外徑／螺孔大徑。
    pub nominal_diameter: f64,
    /// 螺距（mm）。
    pub pitch: f64,
    /// 攻牙底孔徑建議值（mm），即螺孔切削孔徑的預設值。
    pub tap_drill_diameter: f64,
    /// 牙型（M／UNC／UNF 三角牙，Tr 梯形牙）。
    pub profile: ThreadProfile,
}

impl ThreadPreset {
    /// 完整標示（下拉項目文字），例如 `M6 × 1.0`、`Tr12 × 3`。
    pub fn label(&self) -> String {
        self.label.to_owned()
    }

    /// 指定螺距的標示（選內建規格後改螺距時用），例如 `M6 × 0.75`；
    /// 螺距等於預設值時回完整標示（UNC／UNF 的 `(4.17mm)` 保留）。
    pub fn label_with_pitch(&self, pitch: f64) -> String {
        if (pitch - self.pitch).abs() < 1e-9 {
            self.label()
        } else {
            format!("{} × {}", self.designation, trim_pitch(pitch))
        }
    }
}

/// 螺距顯示：至少一位小數（1.0 不寫成 1），尾隨 0 去掉（1.25 保留）。
fn trim_pitch(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0');
    let s = if s.ends_with('.') {
        format!("{s}0")
    } else {
        s.to_owned()
    };
    s
}

// 常用螺紋規格的靜態表（公制 M／UNC／UNF／Tr）：選規格時查表帶入
// 牙距與底孔，存檔只存選定的數值，不依賴這張表版本。
/// 內建螺紋規格表（螺孔與實體螺紋共用，順序即兩邊下拉順序）：
/// M3–M20 粗牙、Tr 梯形牙、UNC／UNF（原實體螺紋表已有，
/// 共用後螺孔下拉一併出現，不刪減實體既有項目）。
///
/// 底孔徑：M 粗牙用標準攻牙底孔（約公稱徑−螺距，M14×2.0→12.0、
/// M16×2.0→14.0、M20×2.5→17.5）；Tr 梯形牙用內螺紋小徑
/// D1＝公稱徑−螺距（ISO 2901／DIN 103：Tr8×2→6.0、Tr10×2→8.0、
/// Tr12×3→9.0、Tr16×4→12.0、Tr20×4→16.0）；UNC／UNF 用標準
/// 75% 牙高攻牙底孔（#8-32→3.45、#10-24→3.80、1/4-20→5.11、
/// 5/16-18→6.53、3/8-16→7.94、1/2-13→10.72、1/4-28→5.41、
/// 3/8-24→8.43）。
pub const THREAD_PRESETS: [ThreadPreset; 23] = [
    ThreadPreset {
        designation: "M3",
        label: "M3 × 0.5",
        nominal_diameter: 3.0,
        pitch: 0.5,
        tap_drill_diameter: 2.5,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M4",
        label: "M4 × 0.7",
        nominal_diameter: 4.0,
        pitch: 0.7,
        tap_drill_diameter: 3.3,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M5",
        label: "M5 × 0.8",
        nominal_diameter: 5.0,
        pitch: 0.8,
        tap_drill_diameter: 4.2,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M6",
        label: "M6 × 1.0",
        nominal_diameter: 6.0,
        pitch: 1.0,
        tap_drill_diameter: 5.0,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M8",
        label: "M8 × 1.25",
        nominal_diameter: 8.0,
        pitch: 1.25,
        tap_drill_diameter: 6.8,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M10",
        label: "M10 × 1.5",
        nominal_diameter: 10.0,
        pitch: 1.5,
        tap_drill_diameter: 8.5,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M12",
        label: "M12 × 1.75",
        nominal_diameter: 12.0,
        pitch: 1.75,
        tap_drill_diameter: 10.2,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M14",
        label: "M14 × 2.0",
        nominal_diameter: 14.0,
        pitch: 2.0,
        tap_drill_diameter: 12.0,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M16",
        label: "M16 × 2.0",
        nominal_diameter: 16.0,
        pitch: 2.0,
        tap_drill_diameter: 14.0,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M20",
        label: "M20 × 2.5",
        nominal_diameter: 20.0,
        pitch: 2.5,
        tap_drill_diameter: 17.5,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "Tr8",
        label: "Tr8 × 2",
        nominal_diameter: 8.0,
        pitch: 2.0,
        tap_drill_diameter: 6.0,
        profile: ThreadProfile::Trapezoid,
    },
    ThreadPreset {
        designation: "Tr10",
        label: "Tr10 × 2",
        nominal_diameter: 10.0,
        pitch: 2.0,
        tap_drill_diameter: 8.0,
        profile: ThreadProfile::Trapezoid,
    },
    ThreadPreset {
        designation: "Tr12",
        label: "Tr12 × 3",
        nominal_diameter: 12.0,
        pitch: 3.0,
        tap_drill_diameter: 9.0,
        profile: ThreadProfile::Trapezoid,
    },
    ThreadPreset {
        designation: "Tr16",
        label: "Tr16 × 4",
        nominal_diameter: 16.0,
        pitch: 4.0,
        tap_drill_diameter: 12.0,
        profile: ThreadProfile::Trapezoid,
    },
    ThreadPreset {
        designation: "Tr20",
        label: "Tr20 × 4",
        nominal_diameter: 20.0,
        pitch: 4.0,
        tap_drill_diameter: 16.0,
        profile: ThreadProfile::Trapezoid,
    },
    ThreadPreset {
        designation: "#8-32",
        label: "#8-32 UNC (4.17mm)",
        nominal_diameter: 4.166,
        pitch: 0.794,
        tap_drill_diameter: 3.45,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "#10-24",
        label: "#10-24 UNC (4.83mm)",
        nominal_diameter: 4.826,
        pitch: 1.058,
        tap_drill_diameter: 3.80,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "1/4-20",
        label: "1/4\"-20 UNC (6.35mm)",
        nominal_diameter: 6.35,
        pitch: 1.27,
        tap_drill_diameter: 5.11,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "5/16-18",
        label: "5/16\"-18 UNC (7.94mm)",
        nominal_diameter: 7.938,
        pitch: 1.411,
        tap_drill_diameter: 6.53,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "3/8-16",
        label: "3/8\"-16 UNC (9.53mm)",
        nominal_diameter: 9.525,
        pitch: 1.588,
        tap_drill_diameter: 7.94,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "1/2-13",
        label: "1/2\"-13 UNC (12.7mm)",
        nominal_diameter: 12.7,
        pitch: 1.954,
        tap_drill_diameter: 10.72,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "1/4-28",
        label: "1/4\"-28 UNF (6.35mm)",
        nominal_diameter: 6.35,
        pitch: 0.907,
        tap_drill_diameter: 5.41,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "3/8-24",
        label: "3/8\"-24 UNF (9.53mm)",
        nominal_diameter: 9.525,
        pitch: 1.058,
        tap_drill_diameter: 8.43,
        profile: ThreadProfile::Triangle,
    },
];

/// 以代號或完整標示查內建規格（大小寫不敏感，`m6`、`Tr12`、
/// `Tr12 × 3`、`#8-32` 都可）；查不到回 `None`。
pub fn thread_preset(designation: &str) -> Option<&'static ThreadPreset> {
    let d = designation.trim();
    THREAD_PRESETS
        .iter()
        .find(|p| p.designation.eq_ignore_ascii_case(d) || p.label.eq_ignore_ascii_case(d))
}

/// 螺紋孔規格（V0.21 起 HoleSpec 改為螺紋專用；V0.20 是一般圓孔規格）：
/// 一份命名規格可被全檔案多顆孔引用，先設定好存起來，之後按命名孔
/// 點實體或 Instance 的面就照規格鑽。`diameter` 是攻牙底孔徑（內螺紋
/// 小徑），`thread` 是螺紋標示（例如 `M6 × 1.0`），`pitch` 是螺距（mm）。
/// 切削切真螺旋牙型：底孔為小徑，牙溝往外切到公稱徑
/// （大徑）附近；牙型（60° 三角／30° 梯形）與旋向（右／左）
/// 與實體螺紋對齊，存 `profile`／`left_hand`。公稱徑推導與
/// 退回底孔的條件見 `thread_profile`。實體螺紋的上下導角
/// （leadIn）不適用螺孔：導角是外螺紋兩端倒角方便旋入，
/// 螺孔入口倒角已由沉孔／埋頭（`countersink`）涵蓋，牙溝
/// 刀具在孔口外有 margin、孔底由深度決定，不另設導角。
/// `depth=None` 是貫穿，`Some(mm)` 是盲孔深（自打孔面起算）。
/// 沉孔／埋頭保留（螺孔也可加沉孔）。改這裡的內容，全部引用它的孔一起變。
///
/// 相容：不升 `.d123` 版本。舊檔規格只要有 `pitch`，
/// 載入後既有孔自動變真牙型（幾何會變，這是本版的預期行為）；
/// `pitch=None` 的舊檔遷移客製規格（螺距未知）維持只切底孔，
/// 編輯規格補上螺距後即切真牙。`max_turns` 是後加的可選欄位
/// （比照 `pitch`）：舊檔沒有＝自動（依需要長度÷螺距算建議圈數），
/// 舊版 app 讀新檔會忽略它、照舊用固定上限切，不會拒絕檔案
/// （存回時自訂值遺失，與 `pitch` 的既有取捨相同）。
/// `profile`／`left_hand` 同理是後加可選欄位：舊檔沒有＝
/// 三角牙右旋（標示為 Tr 預設時推導梯形牙），不升版；
/// 舊版 app 讀含梯形／左旋規格的新檔會忽略兩欄、照三角牙
/// 右旋切（幾何不同但不拒絕檔案，存回時兩欄遺失）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HoleSpec {
    pub id: String,
    pub name: String,
    /// 攻牙底孔徑（mm），內螺紋小徑。
    pub diameter: f64,
    /// 螺紋標示（例如 `M6 × 1.0`）；舊檔遷移後為客製標示，不再為空。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// 螺距（mm）；`None` 是舊檔遷移的客製規格（螺距未知）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub countersink: Option<HoleCountersink>,
    /// 牙型切削圈數上限（自訂）：`None`＝自動，依這顆孔需要的
    /// 牙長（盲孔用深度、貫穿用估計宿主厚度）÷螺距算建議圈數
    /// （見 `suggested_thread_turns`／`effective_max_turns`）。
    /// 存規格而非全域設定：上限跟著命名規格走、隨 `.d123` 保存，
    /// 改規格全部引用孔一起變，與深度／螺距同一套語義。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_turns: Option<f64>,
    /// 牙型：`None`＝舊檔／未指定，依標示推導（Tr 預設→梯形牙，
    /// 其餘三角牙，見 `effective_profile`）；新建／編輯規格時
    /// UI／CLI 寫入明確值。舊檔沒有此欄位照常載入切削。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<ThreadProfile>,
    /// 左旋螺紋；`false`（舊檔缺欄位）＝右旋。
    #[serde(default, skip_serializing_if = "is_false")]
    pub left_hand: bool,
}

/// 真牙型切削參數（`HoleSpec::thread_profile` 回傳）：
/// 公稱徑（大徑）、螺距、牙型與旋向。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThreadCut {
    pub nominal_diameter: f64,
    pub pitch: f64,
    pub profile: ThreadProfile,
    pub left_hand: bool,
}

/// 牙長估不出來時的圈數上限退路：貫穿孔估不出宿主厚度
/// （STEP 匯入等，見 `apply_holes`）且規格沒自訂上限時，
/// 牙型切前 `FALLBACK_THREAD_TURNS` 圈，之後的孔壁是底孔徑。
/// 160 圈涵蓋 100mm 厚 M6×1.0 貫穿（100 圈）這類常見厚件；
/// 估得出厚度／盲孔深度時上限改依建議值（自動）或自訂值，
/// 不再被這個固定值封頂。
pub const FALLBACK_THREAD_TURNS: f64 = 160.0;

/// 建議牙型圈數：需要的牙長（盲孔深度或貫穿宿主厚度，mm）
/// 除以螺距、無條件進位到整圈（至少 1 圈）。長度或螺距
/// 不合法（非有限、≤0）回 `None`，呼叫端退回
/// `FALLBACK_THREAD_TURNS`。UI 顯示建議值與自動上限共用此函式，
/// 保證畫面數字與實際切削一致。
pub fn suggested_thread_turns(length_mm: f64, pitch: f64) -> Option<f64> {
    if !length_mm.is_finite() || length_mm <= 0.0 || !pitch.is_finite() || pitch <= 0.0 {
        return None;
    }
    Some((length_mm / pitch).ceil().max(1.0))
}

impl HoleSpec {
    /// 公稱徑（大徑，mm）推導：優先對照內建規格表（標示等於
    /// 預設標示／代號，或以代號開頭，例如 `M6 × 0.75`、
    /// `Tr12 × 3`、`#8-32 UNC (4.17mm)`）；再解析標示開頭的
    /// `M<數字>`／`Tr<數字>`（`M10x1.5`、`m8`、`Tr16` 都可）；
    /// 標示沒有公稱徑（客製標示）時用「底孔徑＋螺距」——標準
    /// 攻牙底孔約為公稱徑減一個螺距（M6：5.0＋1.0＝6.0、
    /// Tr12：9.0＋3.0＝12.0）。螺距未知且標示也沒有公稱徑時
    /// 回 `None`。
    pub fn nominal_diameter(&self) -> Option<f64> {
        if let Some(thread) = &self.thread {
            let t = thread.trim();
            if let Some(p) = THREAD_PRESETS.iter().find(|p| {
                t.eq_ignore_ascii_case(p.label)
                    || t.eq_ignore_ascii_case(p.designation)
                    || t.get(..p.designation.len()).is_some_and(|head| {
                        head.eq_ignore_ascii_case(p.designation)
                            && t[p.designation.len()..]
                                .chars()
                                .next()
                                .is_some_and(|c| !c.is_ascii_digit() && c != '.')
                    })
            }) {
                return Some(p.nominal_diameter);
            }
            let rest = t
                .strip_prefix(['M', 'm'])
                .or_else(|| t.strip_prefix("Tr"))
                .or_else(|| t.strip_prefix("tr"))
                .or_else(|| t.strip_prefix("TR"));
            if let Some(rest) = rest {
                let num: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                    .collect();
                if let Ok(v) = num.parse::<f64>()
                    && v.is_finite()
                    && v > 0.0
                {
                    return Some(v);
                }
            }
        }
        self.pitch
            .filter(|p| p.is_finite() && *p > 0.0)
            .map(|p| self.diameter + p)
    }

    /// 生效牙型：規格明確存了 `profile` 用它；沒有（舊檔）
    /// 依標示推導——對照內建表（Tr 預設→梯形牙）或 `Tr` 開頭
    /// →梯形牙，其餘三角牙。
    pub fn effective_profile(&self) -> ThreadProfile {
        if let Some(profile) = self.profile {
            return profile;
        }
        if let Some(thread) = &self.thread {
            let t = thread.trim();
            if let Some(p) = thread_preset(t) {
                return p.profile;
            }
            if t.starts_with("Tr") || t.starts_with("tr") || t.starts_with("TR") {
                return ThreadProfile::Trapezoid;
            }
        }
        ThreadProfile::Triangle
    }

    /// 真牙型切削參數；`None` 表示退回只切底孔。
    /// 退回條件：螺距未知、公稱徑推不出來、底孔徑不小於公稱徑
    /// （牙高 ≤ 0）、牙高（(公稱徑−底孔徑)/2）超過 0.7 個螺距
    /// （底孔太小，牙溝截面會自交）、或螺距大於底孔徑（螺旋升角
    /// 過大，掃掠不穩）。ISO 粗牙與 Tr 梯形牙的牙高約 0.5 個
    /// 螺距，都在範圍內。
    pub fn thread_profile(&self) -> Option<ThreadCut> {
        let pitch = self.pitch.filter(|p| p.is_finite() && *p > 0.0)?;
        let nominal = self.nominal_diameter()?;
        let height = (nominal - self.diameter) / 2.0;
        if height <= 0.01 || height > 0.7 * pitch || pitch > self.diameter || self.diameter <= 0.4 {
            return None;
        }
        Some(ThreadCut {
            nominal_diameter: nominal,
            pitch,
            profile: self.effective_profile(),
            left_hand: self.left_hand,
        })
    }

    /// 這顆孔實際生效的牙型圈數上限：規格自訂值優先；自動
    /// （`max_turns=None`）依需要牙長 `needed_len`（盲孔深度／
    /// 貫穿估計宿主厚度，mm）算建議圈數；需要長度未知
    /// （貫穿估不出厚度）退回 `FALLBACK_THREAD_TURNS`。
    /// 實際切削圈數 = min(需要圈數, 本上限)，見 `apply_holes`。
    pub fn effective_max_turns(&self, needed_len: Option<f64>, pitch: f64) -> f64 {
        if let Some(turns) = self.max_turns.filter(|t| t.is_finite() && *t > 0.0) {
            return turns;
        }
        needed_len
            .and_then(|len| suggested_thread_turns(len, pitch))
            .unwrap_or(FALLBACK_THREAD_TURNS)
    }

    /// 牙型未切／只切前段時的中文提示（session 串在操作訊息後，
    /// core_msg 同步翻譯）；真牙型完整切削時回 `None`。
    /// `depth` 是這顆孔的實際深度（`None` 貫穿：宿主厚度未知，
    /// 不因牙數上限提示，限制寫在 help）。自動上限等於建議圈數，
    /// 盲孔永遠切滿、不提示；只有自訂上限小於需要圈數才提示。
    pub fn thread_notice(&self, depth: Option<f64>) -> Option<&'static str> {
        match self.thread_profile() {
            None => Some(if self.pitch.is_none() {
                "螺距未知，牙型未切削，僅切底孔（編輯規格補上螺距即可切真牙型）"
            } else {
                "底孔徑與公稱徑／螺距不合，牙型未切削，僅切底孔"
            }),
            Some(cut) => depth
                .filter(|d| *d > self.effective_max_turns(depth, cut.pitch) * cut.pitch)
                .map(|_| "牙數超過上限，牙型只切前段，其餘為底孔"),
        }
    }

    /// 檢查規格內容；錯誤訊息是中文，session 直接回傳給使用者。
    /// 不強制 `thread`／`pitch` 有值：舊檔遷移的客製規格螺距未知，
    /// 仍須能切削；新建／編輯走 `normalized` 會補上標示。
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("孔規格名稱不可空白".into());
        }
        if !self.diameter.is_finite() || self.diameter <= 0.0 {
            return Err("孔徑必須大於 0".into());
        }
        if let Some(thread) = &self.thread {
            if thread.trim().is_empty() {
                return Err("螺紋規格不可空白".into());
            }
            if thread.chars().count() > 80 {
                return Err("螺紋規格太長".into());
            }
        }
        if self.pitch.is_some_and(|p| !p.is_finite() || p <= 0.0) {
            return Err("螺距必須大於 0".into());
        }
        if self.depth.is_some_and(|d| !d.is_finite() || d <= 0.0) {
            return Err("孔深必須大於 0".into());
        }
        if self.max_turns.is_some_and(|t| !t.is_finite() || t <= 0.0) {
            return Err("牙型圈數上限必須大於 0".into());
        }
        if let Some(cs) = self.countersink {
            if !cs.diameter.is_finite() || cs.diameter <= self.diameter {
                return Err("沉孔直徑必須大於孔徑".into());
            }
            if !cs.depth.is_finite() || cs.depth <= 0.0 {
                return Err("沉孔深度必須大於 0".into());
            }
            if self.depth.is_some_and(|d| cs.depth >= d) {
                return Err("沉孔深度必須小於孔深".into());
            }
        }
        Ok(())
    }

    /// 客製螺紋標示存語言中立 token：有螺距寫 `custom × {螺距}`，
    /// 沒有（舊檔遷移）寫 `custom Ø{底孔徑}`；顯示時由 UI 依語系組字，
    /// 不把中文寫進檔案（英文介面才不會顯示中文標示）。
    fn custom_label(&self) -> String {
        match self.pitch {
            Some(pitch) => format!("custom × {}", trim_pitch(pitch)),
            None => {
                let d = format!("{:.3}", self.diameter);
                let d = d.trim_end_matches('0').trim_end_matches('.');
                format!("custom Ø{d}")
            }
        }
    }

    /// 舊檔已存的中文客製標示（`客製螺紋 × …`／`客製螺紋 Ø…`）
    /// 轉成語言中立 token；不是客製標示回 `None`（使用者自填標示不動）。
    fn canonical_custom_label(thread: &str) -> Option<String> {
        let rest = thread.strip_prefix("客製螺紋")?.trim_start();
        if rest.starts_with('×') || rest.starts_with('Ø') {
            Some(format!("custom {rest}"))
        } else {
            None
        }
    }

    pub(crate) fn normalized(mut self) -> Self {
        self.name = self.name.trim().to_owned();
        self.thread = self
            .thread
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty());
        if let Some(canonical) = self
            .thread
            .as_deref()
            .and_then(Self::canonical_custom_label)
        {
            self.thread = Some(canonical);
        }
        if self.thread.is_none() {
            // 螺紋專用：沒有標示就補客製標示（舊檔遷移也走這裡）
            self.thread = Some(self.custom_label());
        }
        self
    }

    /// 舊檔遷移：一般孔規格（無螺紋標示）轉客製螺紋規格，
    /// 孔徑／深度／沉孔不動；螺距未知，牙型不切、僅切底孔。
    pub(crate) fn migrate_legacy(&mut self) {
        if self.thread.as_deref().is_none_or(|t| t.trim().is_empty()) {
            self.thread = Some(self.custom_label());
        } else if let Some(canonical) = self
            .thread
            .as_deref()
            .and_then(Self::canonical_custom_label)
        {
            // 舊檔存的中文客製標示轉語言中立 token，顯示時依語系組字
            self.thread = Some(canonical);
        }
    }
}
