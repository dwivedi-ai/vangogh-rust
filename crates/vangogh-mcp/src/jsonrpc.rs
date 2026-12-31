//! JSON-RPC 2.0 framing for MCP (the subset a server needs: requests in, responses out,
//! notifications ignored or acted on, batches tolerated).

use serde_json::{Value, json};

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;
/// MCP: `resources/read` of a URI the server doesn't have.
pub const RESOURCE_NOT_FOUND: i64 = -32002;

/// A protocol-level error (tool failures are *results* with `isError: true`, not these).
#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> RpcError {
        RpcError { code, message: message.into(), data: None }
    }
    pub fn invalid_params(message: impl Into<String>) -> RpcError {
        RpcError::new(INVALID_PARAMS, message)
    }
    pub fn internal(message: impl Into<String>) -> RpcError {
        RpcError::new(INTERNAL_ERROR, message)
    }
}

/// One message from the client.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    /// A response to a server→client request. This server sends none, so they are ignored.
    Response,
    /// Not a valid JSON-RPC 2.0 message; answer with this error (id null when unknown).
    Invalid {
        id: Value,
        error: RpcError,
    },
}

/// Classify one JSON value (not a batch).
pub fn classify(v: &Value) -> Incoming {
    let Some(obj) = v.as_object() else {
        return Incoming::Invalid {
            id: Value::Null,
            error: RpcError::new(INVALID_REQUEST, "a JSON-RPC message must be an object"),
        };
    };
    // A usable id (string or integer) lets the error reach the right request.
    let id = match obj.get("id") {
        Some(id @ Value::String(_)) => Some(id.clone()),
        Some(id @ Value::Number(n)) if n.is_i64() || n.is_u64() => Some(id.clone()),
        _ => None,
    };
    let invalid = |message: &str| Incoming::Invalid {
        id: id.clone().unwrap_or(Value::Null),
        error: RpcError::new(INVALID_REQUEST, message),
    };
    if obj.get("jsonrpc") != Some(&json!("2.0")) {
        return invalid("\"jsonrpc\" must be \"2.0\"");
    }
    let Some(method) = obj.get("method") else {
        if obj.contains_key("result") || obj.contains_key("error") {
            return Incoming::Response;
        }
        return invalid("missing \"method\"");
    };
    let Some(method) = method.as_str() else { return invalid("\"method\" must be a string") };
    let params = match obj.get("params") {
        None | Some(Value::Null) => Value::Object(Default::default()),
        Some(p @ (Value::Object(_) | Value::Array(_))) => p.clone(),
        Some(_) => return invalid("\"params\" must be an object or an array"),
    };
    match obj.get("id") {
        None => Incoming::Notification { method: method.to_string(), params },
        Some(_) => match id {
            Some(id) => Incoming::Request { id, method: method.to_string(), params },
            None => invalid("\"id\" must be a string or an integer"),
        },
    }
}

pub fn result(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

pub fn error(id: &Value, e: &RpcError) -> Value {
    let mut err = json!({ "code": e.code, "message": e.message });
    if let Some(d) = &e.data {
        err["data"] = d.clone();
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": err })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_requests_notifications_and_responses() {
        assert_eq!(
            classify(&json!({"jsonrpc":"2.0","id":1,"method":"ping"})),
            Incoming::Request { id: json!(1), method: "ping".into(), params: json!({}) }
        );
        assert_eq!(
            classify(&json!({"jsonrpc":"2.0","id":"a","method":"tools/list","params":{"cursor":null}})),
            Incoming::Request { id: json!("a"), method: "tools/list".into(), params: json!({"cursor":null}) }
        );
        assert_eq!(
            classify(&json!({"jsonrpc":"2.0","method":"notifications/initialized"})),
            Incoming::Notification { method: "notifications/initialized".into(), params: json!({}) }
        );
        assert_eq!(classify(&json!({"jsonrpc":"2.0","id":3,"result":{}})), Incoming::Response);
        assert_eq!(classify(&json!({"jsonrpc":"2.0","id":3,"error":{"code":1,"message":"x"}})), Incoming::Response);
    }

    #[test]
    fn rejects_malformed_messages_keeping_the_id_when_usable() {
        let bad = |v: Value| match classify(&v) {
            Incoming::Invalid { id, error } => (id, error.code),
            other => panic!("expected invalid, got {other:?}"),
        };
        assert_eq!(bad(json!([1])), (Value::Null, INVALID_REQUEST));
        assert_eq!(bad(json!("x")), (Value::Null, INVALID_REQUEST));
        assert_eq!(bad(json!({"id":1,"method":"ping"})), (json!(1), INVALID_REQUEST));
        assert_eq!(bad(json!({"jsonrpc":"1.0","id":1,"method":"ping"})), (json!(1), INVALID_REQUEST));
        assert_eq!(bad(json!({"jsonrpc":"2.0","id":2})), (json!(2), INVALID_REQUEST));
        assert_eq!(bad(json!({"jsonrpc":"2.0","id":2,"method":5})), (json!(2), INVALID_REQUEST));
        assert_eq!(bad(json!({"jsonrpc":"2.0","id":2,"method":"ping","params":3})), (json!(2), INVALID_REQUEST));
        assert_eq!(bad(json!({"jsonrpc":"2.0","id":null,"method":"ping"})), (Value::Null, INVALID_REQUEST));
        assert_eq!(bad(json!({"jsonrpc":"2.0","id":1.5,"method":"ping"})), (Value::Null, INVALID_REQUEST));
        assert_eq!(bad(json!({"jsonrpc":"2.0","id":{},"method":"ping"})), (Value::Null, INVALID_REQUEST));
    }

    #[test]
    fn builds_responses() {
        assert_eq!(result(&json!(7), json!({})), json!({"jsonrpc":"2.0","id":7,"result":{}}));
        let mut e = RpcError::invalid_params("nope");
        assert_eq!(
            error(&json!("x"), &e),
            json!({"jsonrpc":"2.0","id":"x","error":{"code":INVALID_PARAMS,"message":"nope"}})
        );
        e.data = Some(json!({"uri":"vangogh://x"}));
        assert_eq!(error(&json!("x"), &e)["error"]["data"], json!({"uri":"vangogh://x"}));
    }
}
