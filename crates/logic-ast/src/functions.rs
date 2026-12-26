//! 自訂函式：定義、參數，以及執行它的積木。格式和 Blockly 的 `procedures_*` 相同，
//! 執行的積木以名稱對應定義（不分大小寫），所以改名或改參數時要一起改。
//!
//! 參數在檔案裡也是變數，但只在函式裡有效，不會改到外面同名的變數。

use crate::catalog::Shape;
use crate::{Block, Variable, Workspace};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// 函式的定義。
#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    /// 定義積木的編號。
    pub block: String,
    pub name: String,
    /// 參數的（變數編號, 名稱）。
    pub params: Vec<(String, String)>,
    pub returns: bool,
}

/// 是不是執行函式的積木。
pub fn is_call(kind: &str) -> bool {
    matches!(kind, "procedures_callnoreturn" | "procedures_callreturn")
}

pub(crate) fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl Block {
    fn state(&self, key: &str) -> Option<&Value> {
        self.extra.get("extraState")?.get(key)
    }

    /// 執行的積木要執行哪個函式。
    pub fn call_name(&self) -> &str {
        self.state("name").and_then(Value::as_str).unwrap_or_default()
    }

    /// 執行的積木上顯示的參數名稱。
    pub fn call_params(&self) -> Vec<&str> {
        let list = self.state("params").and_then(Value::as_array);
        list.into_iter().flatten().map(|p| p.as_str().unwrap_or_default()).collect()
    }

    /// 執行這個函式的新積木；參數先填 0。
    pub fn call(f: &Function, id: &mut dyn FnMut() -> String) -> Self {
        let kind = if f.returns { "procedures_callreturn" } else { "procedures_callnoreturn" };
        let mut out = Self::new(kind, &id());
        out.set_call(&f.name, f.params.iter().map(|p| p.1.as_str()).collect());
        out.fill_inputs(id);
        out
    }

    fn set_call(&mut self, name: &str, params: Vec<&str>) {
        let state = if params.is_empty() { json!({ "name": name }) } else { json!({ "name": name, "params": params }) };
        self.extra.insert("extraState".into(), state);
    }

    fn set_params(&mut self, params: &[(String, String)]) {
        let mut state = match self.extra.remove("extraState") {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        };
        state.remove("params");
        if !params.is_empty() {
            let list = params.iter().map(|(id, name)| json!({ "name": name, "id": id })).collect();
            state.insert("params".into(), Value::Array(list));
        }
        if !state.is_empty() {
            self.extra.insert("extraState".into(), Value::Object(state));
        }
    }

    /// 換掉函式參數的變數編號。
    pub(crate) fn swap_params(&mut self, ids: &HashMap<String, String>) {
        let params = self.extra.get_mut("extraState").and_then(|s| s.get_mut("params")).and_then(Value::as_array_mut);
        for p in params.into_iter().flatten() {
            if let Some(new) = p.get("id").and_then(Value::as_str).and_then(|id| ids.get(id)) {
                p["id"] = new.as_str().into();
            }
        }
    }

    /// 「中途離開」積木有沒有要傳回的值。Blockly 記成一小段 XML，沒寫時是有。
    pub(crate) fn gives_value(&self) -> bool {
        let state = self.extra.get("extraState").and_then(Value::as_str);
        state.is_none_or(|s| !s.contains("value=\"0\""))
    }

    fn set_gives_value(&mut self, on: bool) {
        let state = format!("<mutation value=\"{}\"></mutation>", u8::from(on));
        self.extra.insert("extraState".into(), state.into());
    }
}

impl Workspace {
    /// 這塊定義的函式；不是定義積木時是 `None`。
    pub fn function(&self, b: &Block) -> Option<Function> {
        if b.shape()? != Shape::Function {
            return None;
        }
        let list = b.state("params").and_then(Value::as_array);
        let param = |p: &Value| {
            let text = |key: &str| p.get(key).and_then(Value::as_str);
            let id = text("id").map(str::to_owned);
            // 舊檔案只記名稱
            let known = self.variables.iter().find(|v| match &id {
                Some(id) => v.id == *id,
                None => text("name").is_some_and(|n| same_name(n, &v.name)),
            });
            let name = known.map(|v| v.name.as_str()).or(text("name")).unwrap_or_default().to_owned();
            (id.or(known.map(|v| v.id.clone())).unwrap_or_else(|| name.clone()), name)
        };
        Some(Function {
            block: b.id.clone(),
            name: b.text("NAME").to_owned(),
            params: list.into_iter().flatten().map(param).collect(),
            returns: b.kind == "procedures_defreturn",
        })
    }

    /// 全部的函式，依放置順序。
    pub fn functions(&self) -> Vec<Function> {
        self.stacks.iter().filter_map(|s| self.function(s.first()?)).collect()
    }

    fn function_of(&self, id: &str) -> Option<Function> {
        self.function(self.find(id)?)
    }

    /// 這塊積木就在這個函式裡，或就是它的定義。
    pub fn is_inside(&self, block: &str, function: &str) -> bool {
        self.stacks.iter().filter_map(|s| s.first()).any(|b| {
            let mut found = false;
            b.each(&mut |x| found |= x.id == block);
            found && self.function(b).is_some_and(|f| same_name(&f.name, function))
        })
    }

    /// 沒有別的函式用過的名稱；重複時後面加數字。
    fn free_name(&self, name: &str, own: &str) -> String {
        let list = self.functions();
        let used = |n: &str| list.iter().any(|f| f.block != own && same_name(&f.name, n));
        if !used(name) {
            return name.to_owned();
        }
        (2..).map(|i| format!("{name} {i}")).find(|n| !used(n)).unwrap_or_default()
    }

    /// 函式改名，執行它的積木一起改；和別的函式同名時加上數字。空白不改。
    pub fn rename_function(&mut self, id: &str, name: &str) {
        let Some(old) = self.function_of(id) else { return };
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let name = self.free_name(name, id);
        if let Some(b) = self.find_mut(id) {
            b.set_text("NAME", &name);
        }
        self.each_call(&old.name, &mut |b| {
            let params = b.call_params().into_iter().map(str::to_owned).collect::<Vec<_>>();
            b.set_call(&name, params.iter().map(String::as_str).collect());
        });
    }

    /// 加一個參數；執行它的積木都多一格。
    pub fn add_param(&mut self, id: &str, name: &str) {
        let Some(mut f) = self.function_of(id) else { return };
        if name.trim().is_empty() || f.params.iter().any(|p| same_name(&p.1, name)) {
            return;
        }
        let var = self.variable_named(name.trim());
        f.params.push((var, name.trim().to_owned()));
        self.set_params(&f);
        for call in self.calls(&f.name) {
            self.fit_inputs(&call);
        }
    }

    /// 參數改名：函式裡用到它的積木跟著換，外面同名的變數不受影響。
    pub fn rename_param(&mut self, id: &str, at: usize, name: &str) {
        let Some(mut f) = self.function_of(id) else { return };
        let name = name.trim();
        let taken = f.params.iter().enumerate().any(|(i, p)| i != at && same_name(&p.1, name));
        let Some(old) = f.params.get(at).map(|p| p.0.clone()).filter(|_| !taken && !name.is_empty()) else { return };
        // 沒有別的地方用到就直接改變數的名稱
        let inside = self.param_uses(id, &old);
        if self.variable_uses(&old) == inside + 1 && !self.variables.iter().any(|v| v.id != old && same_name(&v.name, name)) {
            return self.rename_variable(&old, name);
        }
        let new = self.variable_named(name);
        if new != old
            && let Some(b) = self.find_mut(id)
        {
            b.each_mut(&mut |b| b.swap_variable(&old, &new));
        }
        f.params[at] = (new, name.to_owned());
        self.set_params(&f);
        self.drop_unused(&old);
    }

    /// 拿掉參數；各個執行的積木上填的東西移到旁邊。
    pub fn remove_param(&mut self, id: &str, at: usize) {
        let Some(mut f) = self.function_of(id).filter(|f| at < f.params.len()) else { return };
        let (var, _) = f.params.remove(at);
        let count = f.params.len();
        for call in self.calls(&f.name) {
            // 後面的往前遞補，再拿掉多出來的那格
            let Some(b) = self.find_mut(&call) else { continue };
            for (name, _) in &mut b.inputs {
                let Some(i) = name.strip_prefix("ARG").and_then(|n| n.parse::<usize>().ok()) else { continue };
                if i >= at {
                    *name = format!("ARG{}", if i == at { count } else { i - 1 });
                }
            }
        }
        self.set_params(&f);
        for call in self.calls(&f.name) {
            self.fit_inputs(&call);
        }
        self.drop_unused(&var);
    }

    /// 變數改名；當作參數時，定義與執行的積木上的名稱一起改。
    pub fn rename_variable(&mut self, id: &str, name: &str) {
        self.variables.iter_mut().filter(|v| v.id == id).for_each(|v| name.clone_into(&mut v.name));
        // 名稱由變數表取得，重寫一次就會更新
        for f in self.functions().iter().filter(|f| f.params.iter().any(|p| p.0 == id)) {
            self.set_params(f);
        }
    }

    /// 函式裡有幾塊積木用到這個變數，不含參數本身。
    pub fn param_uses(&self, function: &str, var: &str) -> usize {
        let mut n = 0;
        if let Some(b) = self.find(function) {
            b.each(&mut |b| n += usize::from(b.variable() == Some(var)));
        }
        n
    }

    /// 有幾個函式拿這個變數當參數。
    pub(crate) fn as_param(&self, var: &str) -> usize {
        self.functions().iter().filter(|f| f.params.iter().any(|p| p.0 == var)).count()
    }

    /// 放下積木之後：新的函式不和別的同名，「中途離開」有沒有傳回值跟著所在的函式。
    pub(crate) fn fit_functions(&mut self, placed: &str) {
        if let Some(f) = self.function_of(placed) {
            let name = self.free_name(&f.name, placed);
            if let Some(b) = self.find_mut(placed).filter(|_| name != f.name) {
                b.set_text("NAME", &name);
            }
        }
        let mut wrong = Vec::new();
        for f in self.functions() {
            let Some(b) = self.find(&f.block) else { continue };
            b.each(&mut |b| {
                if b.kind == "procedures_ifreturn" && b.gives_value() != f.returns {
                    wrong.push((b.id.clone(), f.returns));
                }
            });
        }
        for (id, returns) in wrong {
            if let Some(b) = self.find_mut(&id) {
                b.set_gives_value(returns);
            }
            self.fit_inputs(&id);
        }
    }

    /// 把參數寫回定義與每個執行它的積木。
    fn set_params(&mut self, f: &Function) {
        if let Some(b) = self.find_mut(&f.block) {
            b.set_params(&f.params);
        }
        let names: Vec<&str> = f.params.iter().map(|p| p.1.as_str()).collect();
        self.each_call(&f.name, &mut |b| {
            let name = b.call_name().to_owned();
            b.set_call(&name, names.clone());
        });
    }

    fn calls(&self, name: &str) -> Vec<String> {
        let blocks = self.blocks().into_iter();
        blocks.filter(|b| is_call(&b.kind) && same_name(b.call_name(), name)).map(|b| b.id.clone()).collect()
    }

    fn each_call(&mut self, name: &str, f: &mut dyn FnMut(&mut Block)) {
        for b in self.stacks.iter_mut().flatten() {
            b.each_mut(&mut |b| {
                if is_call(&b.kind) && same_name(b.call_name(), name) {
                    f(b);
                }
            });
        }
    }

    /// 這個名稱的變數；沒有就加一個。
    fn variable_named(&mut self, name: &str) -> String {
        match self.variables.iter().find(|v| same_name(&v.name, name)) {
            Some(v) => v.id.clone(),
            None => self.add_variable(name),
        }
    }

    fn drop_unused(&mut self, var: &str) {
        if self.variable_uses(var) == 0 {
            self.variables.retain(|v: &Variable| v.id != var);
        }
    }
}
