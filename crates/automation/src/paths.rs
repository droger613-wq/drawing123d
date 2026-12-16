//! 檔案路徑的檢查。MCP 會限制在指定的根資料夾內，CLI 則不限制。

use crate::{ApiError, Code};
use std::path::{Path, PathBuf};

/// 檔案路徑的檢查。MCP 用 `rooted` 限制範圍，CLI 用 `unrestricted`。
pub struct Paths {
    /// (用來接相對路徑的根, 比對用的實際根)
    root: Option<(PathBuf, PathBuf)>,
}

impl Paths {
    pub fn unrestricted() -> Self {
        Self { root: None }
    }

    /// 兩種路徑都保存：`abs` 用來 join（Windows 的 canonicalize 會帶 `\\?\` 前綴，
    /// 拿它 join 時 `..` 不會被解讀），`real` 用來比對範圍。
    pub fn rooted(root: &Path) -> Result<Self, ApiError> {
        let abs = std::path::absolute(root)
            .map_err(|e| ApiError::new(Code::Io, format!("無法解析資料夾 {}：{e}", root.display())))?;
        let real = root
            .canonicalize()
            .map_err(|e| ApiError::new(Code::Io, format!("無法開啟資料夾 {}：{e}", root.display())))?;
        Ok(Self { root: Some((abs, real)) })
    }

    fn resolve(&self, path: &str) -> Result<PathBuf, ApiError> {
        if path.trim().is_empty() {
            return Err(ApiError::new(Code::Usage, "請指定檔案路徑"));
        }
        let Some((abs, real)) = &self.root else {
            return Ok(PathBuf::from(path));
        };
        let joined = abs.join(path);
        let file_name = joined
            .file_name()
            .ok_or_else(|| ApiError::new(Code::Usage, "路徑必須指向檔案"))?;
        let parent = joined.parent().ok_or_else(outside_error)?;
        // 父資料夾要先解析（展開 `..`、符號連結），再接檔名，才能正確比對範圍
        let real_parent = parent
            .canonicalize()
            .map_err(|_| ApiError::new(Code::Io, format!("找不到資料夾 {}", parent.display())))?;
        let mut full = real_parent.join(file_name);
        if full.exists() {
            // 檔案本身可能是符號連結，指向範圍外也要擋下
            full = full
                .canonicalize()
                .map_err(|e| ApiError::new(Code::Io, format!("無法開啟 {}：{e}", full.display())))?;
        }
        if !full.starts_with(real) {
            return Err(outside_error());
        }
        Ok(full)
    }

    /// 讀取用：路徑必須是既有的檔案，副檔名要在 `exts` 內（不分大小寫）。
    pub fn input(&self, path: &str, exts: &[&str]) -> Result<PathBuf, ApiError> {
        let full = self.resolve(path)?;
        check_ext(&full, exts)?;
        if !full.is_file() {
            return Err(ApiError::new(Code::Io, format!("找不到檔案 {}", full.display())));
        }
        Ok(full)
    }

    /// 寫入用：父資料夾要存在；目的檔已存在時，沒給 `force` 會拒絕覆蓋。
    pub fn output(&self, path: &str, exts: &[&str], force: bool) -> Result<PathBuf, ApiError> {
        let full = self.resolve(path)?;
        check_ext(&full, exts)?;
        if let Some(parent) = full.parent().filter(|p| !p.as_os_str().is_empty())
            && !parent.is_dir()
        {
            return Err(ApiError::new(Code::Io, format!("資料夾不存在：{}", parent.display())));
        }
        if full.exists() && !force {
            return Err(ApiError::new(Code::Exists, format!("檔案已存在：{}", full.display()))
                .with_hint("要覆蓋請加 force"));
        }
        Ok(full)
    }
}

impl Paths {
    /// 輸出資料夾用（逐格 PNG）：上層資料夾要存在；資料夾本身不存在時由呼叫端建立。
    /// 已存在但不是資料夾時報錯。
    pub fn output_dir(&self, path: &str) -> Result<PathBuf, ApiError> {
        let full = self.resolve(path.trim_end_matches(['/', '\\']))?;
        if let Some(parent) = full.parent().filter(|p| !p.as_os_str().is_empty())
            && !parent.is_dir()
        {
            return Err(ApiError::new(Code::Io, format!("資料夾不存在：{}", parent.display())));
        }
        if full.exists() && !full.is_dir() {
            return Err(ApiError::new(Code::Usage, format!("不是資料夾：{}", full.display()))
                .with_hint("--out 要指定輸出影格的資料夾"));
        }
        Ok(full)
    }

    /// 與 `output_dir` 同一層的另一個資料夾（`名稱-2` 等），一樣受範圍限制。
    pub fn sibling_dir(&self, dir: &Path, name: &str) -> Result<PathBuf, ApiError> {
        let sib = dir.with_file_name(name);
        if let Some((_, real)) = &self.root
            && !sib.starts_with(real)
        {
            return Err(outside_error());
        }
        Ok(sib)
    }
}

fn outside_error() -> ApiError {
    ApiError::new(Code::Io, "路徑在允許的資料夾之外").with_hint("只能使用指定資料夾內的路徑")
}

fn check_ext(path: &Path, exts: &[&str]) -> Result<(), ApiError> {
    let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
    if ext.as_deref().is_some_and(|e| exts.contains(&e)) {
        return Ok(());
    }
    let list = exts.iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join("、");
    Err(ApiError::new(Code::Usage, format!("副檔名不支援：{}", path.display()))
        .with_hint(format!("可用的副檔名：{list}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir;

    const EXTS: [&str; 2] = ["d123", "json"];

    #[test]
    fn rooted_限制範圍() {
        let dir = test_dir("paths-rooted");
        let root = dir.join("root");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("in.d123"), b"x").unwrap();
        std::fs::write(dir.join("outside.d123"), b"x").unwrap();
        let paths = Paths::rooted(&root).unwrap();

        // 根目錄內的相對路徑可以讀
        assert!(paths.input("in.d123", &EXTS).is_ok());
        // `..` 跳出根目錄
        assert_eq!(paths.input("../outside.d123", &EXTS).unwrap_err().code, Code::Io);
        // 根目錄外的絕對路徑
        let abs_outside = dir.join("outside.d123");
        let abs_text = abs_outside.to_string_lossy().into_owned();
        assert_eq!(paths.input(&abs_text, &EXTS).unwrap_err().code, Code::Io);
    }

    #[test]
    fn 副檔名不符回傳_usage() {
        let paths = Paths::unrestricted();
        let err = paths.input("a.exe", &EXTS).unwrap_err();
        assert_eq!(err.code, Code::Usage);
        assert!(err.hint.unwrap().contains(".d123"));
    }

    #[test]
    fn output_拒絕覆蓋除非_force() {
        let dir = test_dir("paths-output");
        let paths = Paths::rooted(&dir).unwrap();
        std::fs::write(dir.join("a.d123"), b"x").unwrap();
        assert_eq!(paths.output("a.d123", &EXTS, false).unwrap_err().code, Code::Exists);
        assert!(paths.output("a.d123", &EXTS, true).is_ok());
    }
}
