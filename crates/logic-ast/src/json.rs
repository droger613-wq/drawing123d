//! 不靠遞迴的 JSON 讀取。Blockly 把一串積木逐層包起來，100 塊就有 200 層，
//! 超過 `serde_json` 的 128 層上限；網頁版的堆疊也不夠大。

use crate::LoadError;
use serde_json::{Map, Value};

/// 最多幾層，擋住惡意檔案；約 1,200 塊積木接成一串。
const MAX_DEPTH: usize = 2400;

enum Open {
    List(Vec<Value>),
    Object(Map<String, Value>, String),
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl Reader<'_> {
    fn peek(&mut self) -> Option<u8> {
        let b = self.text.as_bytes();
        while matches!(b.get(self.at), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.at += 1;
        }
        b.get(self.at).copied()
    }

    fn take(&mut self, want: u8) -> bool {
        let found = self.peek() == Some(want);
        if found {
            self.at += 1;
        }
        found
    }

    fn fail<T>(&self) -> Result<T, LoadError> {
        Err(LoadError::Syntax(self.at))
    }

    /// 字串、數字、true、false、null。
    fn leaf(&mut self) -> Result<Value, LoadError> {
        let from = self.at;
        let b = self.text.as_bytes();
        let mut end = from;
        if b.get(from) == Some(&b'"') {
            end += 1;
            while let Some(c) = b.get(end) {
                match c {
                    b'"' => break,
                    b'\\' => end += 2,
                    _ => end += 1,
                }
            }
            end += 1;
        } else {
            while b.get(end).is_some_and(|c| !matches!(c, b',' | b']' | b'}' | b' ' | b'\t' | b'\r' | b'\n')) {
                end += 1;
            }
        }
        let value = self.text.get(from..end).and_then(|t| serde_json::from_str(t).ok());
        self.at = end;
        value.ok_or(LoadError::Syntax(from))
    }

    fn key(&mut self) -> Result<String, LoadError> {
        if self.peek() != Some(b'"') {
            return self.fail();
        }
        match self.leaf()? {
            Value::String(key) if self.take(b':') => Ok(key),
            _ => self.fail(),
        }
    }
}

pub(crate) fn parse(text: &str) -> Result<Value, LoadError> {
    let mut r = Reader { text, at: 0 };
    let mut open: Vec<Open> = Vec::new();
    loop {
        if open.len() > MAX_DEPTH {
            return Err(LoadError::TooDeep);
        }
        let mut done = match r.peek() {
            Some(b'[') => {
                r.at += 1;
                if !r.take(b']') {
                    open.push(Open::List(Vec::new()));
                    continue;
                }
                Value::Array(Vec::new())
            }
            Some(b'{') => {
                r.at += 1;
                if !r.take(b'}') {
                    let key = r.key()?;
                    open.push(Open::Object(Map::new(), key));
                    continue;
                }
                Value::Object(Map::new())
            }
            Some(_) => r.leaf()?,
            None => return r.fail(),
        };
        // 放進外層；外層也結束就繼續往外
        loop {
            match open.pop() {
                None => return if r.peek().is_none() { Ok(done) } else { r.fail() },
                Some(Open::List(mut list)) => {
                    list.push(done);
                    if r.take(b',') {
                        open.push(Open::List(list));
                        break;
                    }
                    if !r.take(b']') {
                        return r.fail();
                    }
                    done = Value::Array(list);
                }
                Some(Open::Object(mut map, key)) => {
                    map.insert(key, done);
                    if r.take(b',') {
                        let key = r.key()?;
                        open.push(Open::Object(map, key));
                        break;
                    }
                    if !r.take(b'}') {
                        return r.fail();
                    }
                    done = Value::Object(map);
                }
            }
        }
    }
}
