//! 背景幾何執行緒：佇列與計算類任務分派。

use super::*;

pub struct KernelWorker {
    #[cfg(not(target_arch = "wasm32"))]
    tx: mpsc::Sender<WorkerTask>,
    #[cfg(not(target_arch = "wasm32"))]
    rx: mpsc::Receiver<WorkerDone>,
    #[cfg(target_arch = "wasm32")]
    kernel: OcctManifoldKernel,
    #[cfg(target_arch = "wasm32")]
    queue: std::collections::VecDeque<WorkerDone>,
    pending: usize,
}

/// worker 任務分派：匯出類（寫檔或回 bytes）走 run_export_task，
/// 其餘計算/匯入走 run_compute_task。兩邊的 catch-all 是 unreachable，
/// 新增 WorkerTask variant 時 matches! 清單與對應 match 要一起補。
fn run_worker_task(kernel: &mut OcctManifoldKernel, task: WorkerTask) -> WorkerDone {
    if matches!(
        task,
        WorkerTask::Export2dView { .. }
            | WorkerTask::ExportStep { .. }
            | WorkerTask::SolidPartStep { .. }
            | WorkerTask::ExportStl { .. }
            | WorkerTask::Export3mf { .. }
            | WorkerTask::ExportGlb { .. }
            | WorkerTask::ExportAnim { .. }
    ) {
        run_export_task(kernel, task)
    } else {
        run_compute_task(kernel, task)
    }
}

fn run_compute_task(kernel: &mut OcctManifoldKernel, task: WorkerTask) -> WorkerDone {
    match task {
        WorkerTask::Mesh { key, geom } => WorkerDone::Mesh {
            key,
            result: kernel.mesh(&geom),
        },
        WorkerTask::FeaturePreview { request_id, geom } => {
            let result = kernel.mesh(&geom);
            WorkerDone::FeaturePreview {
                request_id,
                geom,
                result,
            }
        }
        WorkerTask::VerifyGeoms { request_id, geoms } => {
            verify_geoms_task(kernel, request_id, geoms)
        }
        WorkerTask::SketchRegions { sig, entities } => WorkerDone::SketchRegions {
            sig,
            result: kernel.sketch_regions(&entities),
        },
        WorkerTask::ProjectFace {
            sketch_id,
            geom,
            face,
            matrix,
        } => WorkerDone::ProjectFace {
            sketch_id,
            result: kernel.project_face(&geom, face, &matrix),
        },
        WorkerTask::FaceOutline { tag, geom, face, matrix } => {
            WorkerDone::FaceOutline { tag, result: kernel.project_face(&geom, face, &matrix) }
        }
        WorkerTask::OcctBoolean {
            request_id,
            op,
            ids,
            geom,
            t,
            color,
        } => {
            let result = kernel_api::strict_boolean_mesh(kernel, op, &geom);
            WorkerDone::OcctBoolean {
                request_id,
                op,
                ids,
                geom,
                t,
                color,
                result,
            }
        }
        WorkerTask::MeshBoolean {
            request_id,
            op,
            groups,
            ids,
        } => WorkerDone::MeshBoolean {
            request_id,
            op,
            ids,
            result: kernel.mesh_boolean(op, &groups),
        },
        WorkerTask::ImportStep { name, text, hash } => {
            let result = kernel.step_assembly(text.as_bytes(), &hash);
            WorkerDone::ImportStep {
                name,
                text,
                hash,
                result,
            }
        }
        WorkerTask::Import123dx { file, base, bytes } => {
            let result = kernel.import_123dx(&bytes, &base);
            WorkerDone::Import123dx { file, result }
        }
        WorkerTask::ImportSkp { name, bytes } => {
            let result = geom::skp::parse_skp(&bytes, &name);
            WorkerDone::ImportSkp { name, result }
        }
        _ => unreachable!("run_compute_task 只接受分派給它的任務"),
    }
}

fn verify_geoms_task(
    kernel: &mut OcctManifoldKernel,
    request_id: u64,
    geoms: Vec<Geom>,
) -> WorkerDone {
    let mut out = Vec::with_capacity(geoms.len());
    let mut err = None;
    for g in &geoms {
        match kernel_api::verified_mesh(kernel, g) {
            Ok(m) => out.push((geom_key(g), m.mesh)),
            Err(e) => {
                err = Some(e);
                break;
            }
        }
    }
    let result = match err {
        Some(e) => Err(e),
        None => Ok(out),
    };
    WorkerDone::VerifiedGeoms { request_id, result }
}

impl KernelWorker {
    pub fn spawn() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, req_rx) = mpsc::channel::<WorkerTask>();
            let (res_tx, rx) = mpsc::channel::<WorkerDone>();
            std::thread::spawn(move || {
                let mut kernel = OcctManifoldKernel::new();
                while let Ok(task) = req_rx.recv() {
                    let done =
                        crate::worker_guard::run_guarded(&mut kernel, task, run_worker_task);
                    if res_tx.send(done).is_err() {
                        break;
                    }
                }
            });
            Self { tx, rx, pending: 0 }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self {
                kernel: OcctManifoldKernel::new(),
                queue: std::collections::VecDeque::new(),
                pending: 0,
            }
        }
    }

    pub fn submit(&mut self, task: WorkerTask) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.tx.send(task).is_ok() {
            self.pending += 1;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let done = run_worker_task(&mut self.kernel, task);
            self.queue.push_back(done);
            self.pending += 1;
        }
    }

    pub fn try_recv(&mut self) -> Option<WorkerDone> {
        #[cfg(not(target_arch = "wasm32"))]
        match self.rx.try_recv() {
            Ok(done) => {
                self.pending = self.pending.saturating_sub(1);
                Some(done)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            // 執行緒已不在：沒有結果會再回來，不能一直顯示忙碌
            Err(mpsc::TryRecvError::Disconnected) => {
                self.pending = 0;
                None
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let done = self.queue.pop_front()?;
            self.pending = self.pending.saturating_sub(1);
            Some(done)
        }
    }

    pub fn is_busy(&self) -> bool {
        self.pending > 0
    }
}
