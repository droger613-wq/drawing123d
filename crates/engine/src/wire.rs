//! 要求內容的讀取（全部小端序；字串＝u32 長度＋UTF-8）。編碼端在 src/geom/transport.ts。

pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.0.len() < n {
            return Err("要求資料長度不足".into());
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    pub fn u8(&mut self) -> Result<u8, String> {
        Ok(self.bytes(1)?[0])
    }
    pub fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }
    pub fn f64(&mut self) -> Result<f64, String> {
        Ok(f64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }
    pub fn matrix(&mut self) -> Result<[f64; 16], String> {
        let mut m = [0.0; 16];
        for v in &mut m {
            *v = self.f64()?;
        }
        Ok(m)
    }
    pub fn f64s<const N: usize>(&mut self) -> Result<[f64; N], String> {
        let mut a = [0.0; N];
        for v in &mut a {
            *v = self.f64()?;
        }
        Ok(a)
    }
    pub fn vec_f64(&mut self) -> Result<Vec<f64>, String> {
        let n = self.u32()?;
        (0..n).map(|_| self.f64()).collect()
    }
    pub fn vec_u32(&mut self) -> Result<Vec<u32>, String> {
        let n = self.u32()?;
        (0..n).map(|_| self.u32()).collect()
    }
    pub fn str(&mut self) -> Result<&'a str, String> {
        let n = self.u32()? as usize;
        std::str::from_utf8(self.bytes(n)?).map_err(|_| "要求中的字串不是 UTF-8".into())
    }
}

/// 一個幾何節點：key 是畫面端的 geomKey，同時是形體快取的鍵
pub struct Node {
    pub key: String,
    pub kind: Kind,
}

pub enum Kind {
    Prim { kind: u8, params: Vec<f64> },
    /// 每組先各自聯集，再依序套用 op（0 聯集、1 差集、2 交集）
    Bool { op: u8, groups: Vec<Vec<([f64; 16], Node)>> },
    Step { hash: String },
    Extrude { profile: Profile, dist: f64, draft: f64 },
    Revolve { profile: Profile, axis: [f64; 6], angle: f64 },
    FaceExtrude { base: Box<Node>, face: u32, dist: f64, draft: f64 },
    /// 圓角或倒角
    Blend { base: Box<Node>, edges: Vec<u32>, value: f64, chamfer: bool },
    Shell { base: Box<Node>, faces: Vec<u32>, t: f64, dir: u8 },
    /// 網格物件 → 實體；hash 指向網格資料
    Mesh { hash: String, merge: bool },
    /// 拉伸文字：data 格式見 cadrum/src/d123.cpp d123_text
    Text { z: f64, height: f64, data: Vec<f64> },
    EdgeTweak { base: Box<Node>, edges: Vec<u32>, points: Vec<f64>, delta: [f64; 3] },
    /// 曲面辨識重建（kind 與 data 見 d123_rebuild），做完套用矩陣 m
    Rebuild { m: [f64; 16], kind: u8, data: Vec<f64> },
    /// STEP 裝配體的單一原型零件
    StepPart { hash: String, part: u32 },
}

/// 草圖輪廓：loops 的編碼見 cadrum/src/d123.cpp；point 指定要用哪一個區域
pub struct Profile {
    pub loops: Vec<f64>,
    pub point: [f64; 2],
}

impl Profile {
    fn read(r: &mut Reader) -> Result<Profile, String> {
        Ok(Profile { loops: r.vec_f64()?, point: r.f64s()? })
    }
}

impl Node {
    pub fn read(r: &mut Reader, depth: u32) -> Result<Node, String> {
        if depth > 500 {
            return Err("幾何巢狀層數過多".into());
        }
        let tag = r.u8()?;
        let key = r.str()?.to_owned();
        let kind = match tag {
            0 => {
                let kind = r.u8()?;
                let n = r.u8()?;
                Kind::Prim { kind, params: (0..n).map(|_| r.f64()).collect::<Result<_, _>>()? }
            }
            1 => {
                let op = r.u8()?;
                let ng = r.u32()?;
                let mut groups = Vec::new();
                for _ in 0..ng {
                    let no = r.u32()?;
                    let mut g = Vec::new();
                    for _ in 0..no {
                        let m = r.matrix()?;
                        g.push((m, Node::read(r, depth + 1)?));
                    }
                    groups.push(g);
                }
                Kind::Bool { op, groups }
            }
            2 => Kind::Step { hash: r.str()?.to_owned() },
            3 => Kind::Extrude { profile: Profile::read(r)?, dist: r.f64()?, draft: r.f64()? },
            4 => Kind::Revolve { profile: Profile::read(r)?, axis: r.f64s()?, angle: r.f64()? },
            5 => Kind::FaceExtrude { base: Box::new(Node::read(r, depth + 1)?), face: r.u32()?, dist: r.f64()?, draft: r.f64()? },
            6 | 7 => Kind::Blend { base: Box::new(Node::read(r, depth + 1)?), edges: r.vec_u32()?, value: r.f64()?, chamfer: tag == 7 },
            8 => Kind::Shell { base: Box::new(Node::read(r, depth + 1)?), faces: r.vec_u32()?, t: r.f64()?, dir: r.u8()? },
            9 => Kind::Mesh { hash: r.str()?.to_owned(), merge: r.u8()? != 0 },
            10 => Kind::Text { z: r.f64()?, height: r.f64()?, data: r.vec_f64()? },
            11 => Kind::EdgeTweak { base: Box::new(Node::read(r, depth + 1)?), edges: r.vec_u32()?, points: r.vec_f64()?, delta: r.f64s()? },
            12 => Kind::Rebuild { m: r.matrix()?, kind: r.u8()?, data: r.vec_f64()? },
            13 => Kind::StepPart { hash: r.str()?.to_owned(), part: r.u32()? },
            _ => return Err(format!("未知的幾何節點 {tag}")),
        };
        Ok(Node { key, kind })
    }
}
