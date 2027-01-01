//! 幾何執行緒的 panic 防護：單一任務 panic 時轉成「該任務」的錯誤回覆，
//! 執行緒繼續服務。否則執行緒死掉後結果永遠不會回來，畫面一直顯示忙碌。
//! WASM 是 panic=abort 且沒有背景執行緒，只用在桌面路徑。
//! （OCCT 的 C++ 例外或段錯誤不是 Rust panic，這裡攔不到。）

use crate::direct::{OcctManifoldKernel, WorkerDone, WorkerTask};
use std::panic::{AssertUnwindSafe, catch_unwind};

type Run = fn(&mut OcctManifoldKernel, WorkerTask) -> WorkerDone;
type Reply = Box<dyn FnOnce(String) -> WorkerDone>;

pub(crate) fn run_guarded(
    kernel: &mut OcctManifoldKernel,
    task: WorkerTask,
    run: Run,
) -> WorkerDone {
    let reply = error_reply(&task);
    match catch_unwind(AssertUnwindSafe(|| run(kernel, task))) {
        Ok(done) => done,
        Err(payload) => {
            // panic 可能讓核心快取停在半套狀態，整個換新
            *kernel = OcctManifoldKernel::new();
            let detail = payload
                .downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".to_owned());
            reply(format!("幾何核心發生內部錯誤：{detail}"))
        }
    }
}

/// 在任務被吃掉之前，先記下回覆它需要的識別欄位。
fn error_reply(task: &WorkerTask) -> Reply {
    match task {
        WorkerTask::Mesh { key, .. } => {
            let key = key.clone();
            Box::new(move |e| WorkerDone::Mesh { key, result: Err(e) })
        }
        WorkerTask::FeaturePreview { request_id, geom } => {
            let (request_id, geom) = (*request_id, geom.clone());
            Box::new(move |e| WorkerDone::FeaturePreview {
                request_id,
                geom,
                result: Err(e),
            })
        }
        WorkerTask::VerifyGeoms { request_id, .. } => {
            let request_id = *request_id;
            Box::new(move |e| WorkerDone::VerifiedGeoms {
                request_id,
                result: Err(e),
            })
        }
        WorkerTask::SketchRegions { sig, .. } => {
            let sig = sig.clone();
            Box::new(move |e| WorkerDone::SketchRegions { sig, result: Err(e) })
        }
        WorkerTask::ProjectFace { sketch_id, .. } => {
            let sketch_id = sketch_id.clone();
            Box::new(move |e| WorkerDone::ProjectFace {
                sketch_id,
                result: Err(e),
            })
        }
        WorkerTask::FaceOutline { tag, .. } => {
            let tag = *tag;
            Box::new(move |e| WorkerDone::FaceOutline { tag, result: Err(e) })
        }
        WorkerTask::OcctBoolean {
            request_id,
            op,
            ids,
            geom,
            t,
            color,
        } => {
            let (request_id, op, ids) = (*request_id, *op, ids.clone());
            let (geom, t, color) = (geom.clone(), t.clone(), color.clone());
            Box::new(move |e| WorkerDone::OcctBoolean {
                request_id,
                op,
                ids,
                geom,
                t,
                color,
                result: Err(e),
            })
        }
        WorkerTask::MeshBoolean {
            request_id, op, ids, ..
        } => {
            let (request_id, op, ids) = (*request_id, *op, ids.clone());
            Box::new(move |e| WorkerDone::MeshBoolean {
                request_id,
                op,
                ids,
                result: Err(e),
            })
        }
        WorkerTask::ImportStep { name, hash, .. } => {
            // 失敗路徑不使用 STEP 文字，不必複製整份
            let (name, hash) = (name.clone(), hash.clone());
            Box::new(move |e| WorkerDone::ImportStep {
                name,
                text: String::new(),
                hash,
                result: Err(e),
            })
        }
        WorkerTask::Import123dx { file, .. } => {
            let file = file.clone();
            Box::new(move |e| WorkerDone::Import123dx { file, result: Err(e) })
        }
        WorkerTask::ImportSkp { name, .. } => {
            let name = name.clone();
            Box::new(move |e| WorkerDone::ImportSkp { name, result: Err(e) })
        }
        WorkerTask::SolidPartStep { request_id, .. } => {
            let request_id = *request_id;
            Box::new(move |e| WorkerDone::SolidPartStep {
                request_id,
                result: Err(e),
            })
        }
        WorkerTask::Export2dView { .. }
        | WorkerTask::ExportStep { .. }
        | WorkerTask::ExportStl { .. }
        | WorkerTask::Export3mf { .. }
        | WorkerTask::ExportGlb { .. }
        | WorkerTask::ExportAnim { .. } => {
            Box::new(|e| WorkerDone::ExportFinished { message: Err(e) })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boom(_: &mut OcctManifoldKernel, _: WorkerTask) -> WorkerDone {
        panic!("boom {}", 7)
    }

    #[test]
    fn panic_becomes_the_tasks_own_error() {
        let mut kernel = OcctManifoldKernel::new();
        let task = WorkerTask::SketchRegions {
            sig: "s1".to_owned(),
            entities: Vec::new(),
        };
        match run_guarded(&mut kernel, task, boom) {
            WorkerDone::SketchRegions { sig, result } => {
                assert_eq!(sig, "s1");
                assert!(result.is_err_and(|e| e.contains("boom 7")));
            }
            _ => panic!("回覆類型和任務不符"),
        }
    }
}
