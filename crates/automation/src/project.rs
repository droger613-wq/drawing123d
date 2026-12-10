//! 專案檔的讀取與寫入。寫入先寫暫存檔再改名，寫到一半出錯時不會把舊檔弄壞。

use crate::{ApiError, Code, Paths};
use doc::Doc;
use session::Session;
use std::path::{Path, PathBuf};

pub const PROJECT_EXTS: [&str; 2] = ["d123", "json"];

pub struct Loaded {
    pub session: Session,
    pub path: PathBuf,
    /// 讀入時的內容雜湊，原地存檔前用來確認沒被別人改過。
    pub hash: String,
}

pub fn load(paths: &Paths, file: &str) -> Result<Loaded, ApiError> {
    let path = paths.input(file, &PROJECT_EXTS)?;
    let bytes = std::fs::read(&path)
        .map_err(|e| ApiError::new(Code::Io, format!("讀取 {} 失敗：{e}", path.display())))?;
    let hash = geom::hash_bytes(&bytes);
    let text = String::from_utf8(bytes).map_err(|_| ApiError::new(Code::Format, "專案檔不是 UTF-8 文字"))?;
    // Windows 記事本存的 UTF-8 檔可能帶 BOM，解析前先去掉
    let data = Doc::parse_project_json(text.trim_start_matches('\u{feff}'))
        .map_err(|e| ApiError::new(Code::Format, e))?;
    let mut session = Session::default();
    session.doc.load_data(data);
    Ok(Loaded { session, path, hash })
}

/// 寫到 `<路徑>.<pid>.tmp` 再改名蓋過去；失敗時刪掉暫存檔。
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), ApiError> {
    let mut tmp_name = path.as_os_str().to_owned();
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp_name);
    let result = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    result.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        ApiError::new(Code::Io, format!("寫入 {} 失敗：{e}", path.display()))
    })
}

pub fn save(session: &Session, path: &Path) -> Result<(), ApiError> {
    let text = session
        .doc
        .to_project_json()
        .map_err(|e| ApiError::new(Code::Internal, e))?;
    write_atomic(path, text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir;

    #[test]
    fn 帶_bom_的專案檔可以載入() {
        let dir = test_dir("project-bom");
        let path = dir.join("bom.d123");
        let json = Session::default().doc.to_project_json().unwrap();
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(json.as_bytes());
        std::fs::write(&path, bytes).unwrap();

        let loaded = load(&Paths::unrestricted(), path.to_str().unwrap()).unwrap();
        assert!(loaded.session.doc.nodes.is_empty());
        assert!(!loaded.hash.is_empty());
    }

    #[test]
    fn 不是專案檔回傳_format() {
        let dir = test_dir("project-format");
        let path = dir.join("bad.d123");
        std::fs::write(&path, b"hello").unwrap();
        let err = load(&Paths::unrestricted(), path.to_str().unwrap()).err().unwrap();
        assert_eq!(err.code, Code::Format);
    }
}
