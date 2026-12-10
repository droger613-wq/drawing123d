//! 錯誤代碼與回應格式。CLI 與 MCP 共用同一組代碼，呼叫端用代碼分辨錯誤種類。

use serde::{Serialize, Serializer};
use serde_json::json;

/// 錯誤代碼。字串（`E_*`）給機器讀，`exit_code` 給命令列的結束碼。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    Usage,
    Io,
    Exists,
    Conflict,
    Format,
    Schema,
    NotFound,
    Ambiguous,
    Op,
    Kernel,
    Unsupported,
    Internal,
}

impl Code {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Usage => "E_USAGE",
            Self::Io => "E_IO",
            Self::Exists => "E_EXISTS",
            Self::Conflict => "E_CONFLICT",
            Self::Format => "E_FORMAT",
            Self::Schema => "E_SCHEMA",
            Self::NotFound => "E_NOT_FOUND",
            Self::Ambiguous => "E_AMBIGUOUS",
            Self::Op => "E_OP",
            Self::Kernel => "E_KERNEL",
            Self::Unsupported => "E_UNSUPPORTED",
            Self::Internal => "E_INTERNAL",
        }
    }

    pub fn exit_code(self) -> u8 {
        match self {
            Self::Internal => 1,
            Self::Usage => 2,
            Self::Io | Self::Exists | Self::Conflict => 3,
            Self::Format => 4,
            Self::Schema => 5,
            Self::NotFound | Self::Ambiguous => 6,
            Self::Op | Self::Kernel => 7,
            Self::Unsupported => 8,
        }
    }
}

impl Serialize for Code {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ApiError {
    pub code: Code,
    pub message: String,
    pub op_index: Option<usize>,
    pub hint: Option<String>,
}

impl ApiError {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), op_index: None, hint: None }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn at(mut self, index: usize) -> Self {
        self.op_index = Some(index);
        self
    }
}

pub type ApiResult<T = serde_json::Value> = Result<T, ApiError>;

/// 統一的回應外殼：成功是 `data`，失敗是 `error`。`api` 是格式版本。
pub fn envelope(result: &ApiResult) -> serde_json::Value {
    match result {
        Ok(data) => json!({ "api": 1, "ok": true, "data": data }),
        Err(e) => json!({ "api": 1, "ok": false, "error": e }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_error_shape() {
        let r: ApiResult = Err(ApiError::new(Code::NotFound, "找不到物件"));
        let v = envelope(&r);
        assert_eq!(v["api"], 1);
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"]["code"], "E_NOT_FOUND");
        assert_eq!(Code::NotFound.exit_code(), 6);
    }

    #[test]
    fn envelope_success_shape() {
        let r: ApiResult = Ok(json!({ "file": "a.d123" }));
        let v = envelope(&r);
        assert_eq!(v["ok"], true);
        assert_eq!(v["data"]["file"], "a.d123");
    }
}
