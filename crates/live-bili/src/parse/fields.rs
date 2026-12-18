//! 取字段的小工具：缺了就是 `None`，不用默认值冒充。

use serde_json::Value;

/// 数字字段：数字或者数字字符串都认。
pub(crate) fn num(v: &Value, key: &str) -> Option<u64> {
    as_u64(v.get(key)?)
}

pub(crate) fn as_u64(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// 非空字符串字段。
pub(crate) fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)?.as_str().filter(|s| !s.is_empty())
}

/// 按路径取非空字符串，路径的写法同 `Value::pointer`。
pub(crate) fn text_at<'a>(v: &'a Value, ptr: &str) -> Option<&'a str> {
    v.pointer(ptr)?.as_str().filter(|s| !s.is_empty())
}

/// 报文的 `data`；没有就是 `None`。
pub(crate) fn data(v: &Value) -> Option<&Value> {
    v.get("data").filter(|d| d.is_object())
}
