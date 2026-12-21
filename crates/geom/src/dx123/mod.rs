//! L0 舊版 123D Design（`.123dx`）相容讀取；移植自 V16 `core/dx123.ts`。
//! `.123dx` 是 ZIP 容器，實體幾何是 `Breps.BlobParts/*.smt`（ASM 文字格式 B-rep）；
//! 這裡解 ZIP、解析 ASM 並轉成 STEP 文字，再交給核心既有的 STEP 匯入，保留精確 B-rep。
//! 邊界：本檔只宣告子模組並 re-export 公開路徑（`geom::dx123::*` 不變）；
//! 讀取流程在 `read`，ASM 解析在 `asm`，B 樣條在 `bspline`，轉 STEP 在 `step`，解 ZIP 在 `zip`。
mod asm;
mod bspline;
mod read;
pub(crate) mod step;
mod zip;

pub use asm::{asm_res_abs, asm_unit_scale, parse_asm, AsmModel};
pub use bspline::periodic_to_clamped;
pub use read::{read_123dx, Dx123Part};
pub use step::{asm_to_step, Converted};
pub use zip::{read_zip, ZipEntry};
