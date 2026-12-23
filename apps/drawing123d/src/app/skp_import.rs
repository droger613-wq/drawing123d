//! SketchUp .skp 匯入（桌面與網頁共用）：選檔後丟到背景 worker 用
//! OpenSKP 轉成 GLB 匯入資料，回來後走與 GLB 相同的 `Command::ImportGlb`
//! （單筆 Undo、材質／貼圖／UV 保留為自訂材質）。

use drawing123d_engine::direct::WorkerTask;
use geom::glb::GlbImport;
use session::Command;

use super::state::App;

impl App {
    pub(crate) fn apply_import_skp_bytes(&mut self, name: &str, bytes: &[u8]) {
        self.worker.submit(WorkerTask::ImportSkp {
            name: name.to_owned(),
            bytes: bytes.to_vec(),
        });
        self.set_ok(self.tr("msg.import.skp_running").to_owned());
    }

    pub(crate) fn worker_done_import_skp(&mut self, _name: &str, result: Result<GlbImport, String>) {
        match result {
            Ok(import) => {
                self.exec(Command::ImportGlb { import });
                self.pending_fit = true;
            }
            Err(e) => self.set_err(self.tr_args("err.import.skp_failed", &[("e", &e)])),
        }
    }
}
