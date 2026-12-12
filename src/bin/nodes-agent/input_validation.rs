//! Input-only checks at the existing tools/call boundary. No registry or
//! graph API changes; the native typed decoder and graph transaction remain
//! authoritative for domain validation.
use super::{MAX_EDITS, Workspace, graph_api, node_id};
use serde_json::{Map, Value, json};

pub(super) struct InputError {
    code: &'static str,
    field: &'static str,
    pub(super) message: String,
}

impl InputError {
    fn new(code: &'static str, field: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            field,
            message: message.into(),
        }
    }

    pub(super) fn payload(&self) -> Value {
        json!({
            "error": self.message.chars().take(1024).collect::<String>(),
            "code": self.code,
            "field": self.field
        })
    }
}

fn fields(
    object: &Map<String, Value>,
    required: &[&'static str],
    optional: &[&str],
    context: &'static str,
) -> Result<(), InputError> {
    for &key in required {
        if !object.contains_key(key) {
            return Err(InputError::new(
                "missing_field",
                key,
                "required field missing",
            ));
        }
    }
    if object
        .keys()
        .any(|key| !required.contains(&key.as_str()) && !optional.contains(&key.as_str()))
    {
        return Err(InputError::new(
            "unknown_field",
            context,
            "unexpected field in object",
        ));
    }
    Ok(())
}

fn unsigned(value: &Value, field: &'static str) -> Result<u64, InputError> {
    if !value.is_number() {
        return Err(InputError::new("invalid_type", field, "expected integer"));
    }
    // Preserve the existing decoder's exact integer representation contract.
    // Never round a JSON float to a potentially different revision or offset.
    value.as_u64().ok_or_else(|| {
        InputError::new(
            "out_of_range",
            field,
            "expected an unsigned 64-bit JSON integer (no float coercion)",
        )
    })
}

fn text<'a>(value: &'a Value, field: &'static str) -> Result<&'a str, InputError> {
    value
        .as_str()
        .ok_or_else(|| InputError::new("invalid_type", field, "expected string"))
}

fn validate_request(request: &Value) -> Result<(), InputError> {
    let object = request.as_object().ok_or_else(|| {
        InputError::new(
            "invalid_type",
            "request",
            "expected an object, not positional data",
        )
    })?;
    fields(object, &["api_version", "edits"], &[], "request")?;
    let version = unsigned(&request["api_version"], "api_version")?;
    if version != u64::from(graph_api::API_VERSION) {
        return Err(InputError::new(
            "invalid_value",
            "api_version",
            "unsupported graph API version",
        ));
    }
    let edits = request["edits"]
        .as_array()
        .ok_or_else(|| InputError::new("invalid_type", "edits", "expected an array"))?;
    if edits.is_empty() || edits.len() > MAX_EDITS {
        return Err(InputError::new(
            "out_of_range",
            "edits",
            "expected 1 to 128 edits",
        ));
    }
    for edit in edits {
        if !edit.is_object() {
            return Err(InputError::new(
                "invalid_type",
                "edits",
                "expected edit objects",
            ));
        }
        // Check the original JSON number before the graph API narrows the
        // position to f32; rounding must not admit values outside the canvas.
        if matches!(edit["op"].as_str(), Some("add" | "move")) {
            for coordinate in edit["position"].as_array().into_iter().flatten() {
                if coordinate
                    .as_f64()
                    .is_some_and(|value| !value.is_finite() || value.abs() > 1_000_000.0)
                {
                    return Err(InputError::new(
                        "out_of_range",
                        "position",
                        "node position is outside the canvas range",
                    ));
                }
            }
        }
    }
    // Reuse the native edit grammar for nested missing/unknown fields, tags,
    // types and fixed-size arrays. Do not recreate the CAD command registry.
    serde_json::from_value::<graph_api::Request>(request.clone())
        .map_err(|error| InputError::new("invalid_request", "request", error.to_string()))?;
    Ok(())
}

pub(super) fn validate(workspace: &Workspace, name: &str, args: &Value) -> Result<(), InputError> {
    let (required, optional): (&[&'static str], &[&str]) = match name {
        "agent_catalog" => (&[], &["offset"]),
        "agent_status" => (&[], &[]),
        "agent_graph" | "agent_errors" => (&["project", "revision"], &["offset"]),
        "agent_node" | "agent_geometry" | "agent_export_3mf" => {
            (&["project", "revision", "node"], &[])
        }
        "agent_evaluate" => (&["project", "revision"], &[]),
        "agent_preview" | "agent_edit" => (&["project", "revision", "request"], &[]),
        _ => return Ok(()), // Other tool adapters retain their own validation.
    };
    let object = args
        .as_object()
        .ok_or_else(|| InputError::new("invalid_type", "arguments", "expected object"))?;
    fields(object, required, optional, "arguments")?;
    if let Some(project) = object.get("project") {
        let project = text(project, "project")?;
        if project.is_empty() || project.chars().count() > 128 {
            return Err(InputError::new(
                "out_of_range",
                "project",
                "expected 1 to 128 characters",
            ));
        }
    }
    if let Some(revision) = object.get("revision") {
        unsigned(revision, "revision")?;
    }
    if let Some(offset) = object.get("offset") {
        let offset = unsigned(offset, "offset")?;
        usize::try_from(offset).map_err(|_| {
            InputError::new("out_of_range", "offset", "offset exceeds platform range")
        })?;
    }
    if let Some(node) = object.get("node") {
        let id = node_id(text(node, "node")?)
            .map_err(|message| InputError::new("invalid_id", "node", message))?;
        // Do not disclose node existence for a stale or foreign workspace.
        if args["project"].as_str() == Some(workspace.project.as_str())
            && args["revision"].as_u64() == Some(workspace.revision)
            && workspace.graph.node(id).is_none()
        {
            return Err(InputError::new("unknown_id", "node", "unknown node"));
        }
    }
    if let Some(request) = object.get("request") {
        validate_request(request)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Budget, Graph, Permissions, dispatch_call};

    fn call(workspace: &mut Workspace, name: &str, args: Value) -> Value {
        dispatch_call(
            workspace,
            json!(1),
            "tools/call",
            &json!({"name":name,"arguments":args}),
            &Budget::new(),
        )["result"]
            .clone()
    }

    fn rejected(workspace: &mut Workspace, name: &str, args: Value, code: &str, field: &str) {
        let result = call(workspace, name, args);
        assert_eq!(result["isError"], json!(true), "{result}");
        assert!(result.get("structuredContent").is_none());
        let payload: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(payload["code"], code, "{payload}");
        assert_eq!(payload["field"], field, "{payload}");
        assert!(!payload["error"].as_str().unwrap().is_empty());
    }

    #[test]
    fn input_error_contract_and_exact_boundaries() {
        let mut workspace = Workspace::new(
            Graph::default(),
            Permissions {
                edit: true,
                export: false,
            },
        )
        .unwrap();
        let project = workspace.project.clone();
        rejected(
            &mut workspace,
            "agent_node",
            json!({"project":project,"revision":0}),
            "missing_field",
            "node",
        );
        rejected(
            &mut workspace,
            "agent_catalog",
            json!({"offset":true}),
            "invalid_type",
            "offset",
        );
        rejected(
            &mut workspace,
            "agent_status",
            json!({"unexpected":null}),
            "unknown_field",
            "arguments",
        );
        rejected(
            &mut workspace,
            "agent_graph",
            json!({"project":project,"revision":1e30}),
            "out_of_range",
            "revision",
        );
        for id in ["01", "18446744073709551616", "-1", "１"] {
            rejected(
                &mut workspace,
                "agent_node",
                json!({"project":project,"revision":0,"node":id}),
                "invalid_id",
                "node",
            );
        }
        rejected(
            &mut workspace,
            "agent_node",
            json!({"project":project,"revision":0,"node":u64::MAX.to_string()}),
            "unknown_id",
            "node",
        );
        let result = call(
            &mut workspace,
            "agent_catalog",
            json!({"offset":usize::MAX}),
        );
        assert_eq!(result["isError"], json!(false), "{result}");
        assert_eq!(result["structuredContent"]["nodes"], json!([]));
        assert!(result["structuredContent"]["next_offset"].is_null());
        assert_eq!(workspace.revision, 0);
    }

    #[test]
    fn invalid_edit_keeps_graph_and_evaluation_and_allows_retry() {
        let mut workspace = Workspace::new(
            Graph::default(),
            Permissions {
                edit: true,
                export: false,
            },
        )
        .unwrap();
        let project = workspace.project.clone();
        let added = call(
            &mut workspace,
            "agent_edit",
            json!({"project":project,"revision":0,"request":{"api_version":1,"edits":[
                {"op":"add","alias":"n","kind":"number","position":[0,0]}
            ]}}),
        );
        assert_eq!(added["isError"], json!(false), "{added}");
        let node = added["structuredContent"]["aliases"]["n"].clone();
        let evaluated = call(
            &mut workspace,
            "agent_evaluate",
            json!({"project":project,"revision":1}),
        );
        assert_eq!(evaluated["isError"], json!(false), "{evaluated}");
        let before = workspace.graph.clone();
        for name in ["agent_preview", "agent_edit"] {
            rejected(
                &mut workspace,
                name,
                json!({"project":project,"revision":1,"request":[1,[
                    {"op":"remove","node":node}
                ]]}),
                "invalid_type",
                "request",
            );
            rejected(
                &mut workspace,
                name,
                json!({"project":project,"revision":1,"request":{"api_version":1,"edits":[
                    {"op":"move","node":node,"position":[10,20]},
                    {"op":"move","node":node,"position":[1000000.01,0]}
                ]}}),
                "out_of_range",
                "position",
            );
            rejected(
                &mut workspace,
                name,
                json!({"project":project,"revision":1,"request":{"api_version":1,"edits":[
                    {"op":"move","node":node,"position":[0,0],"extra":true}
                ]}}),
                "invalid_request",
                "request",
            );
            let extreme = call(
                &mut workspace,
                name,
                json!({"project":project,"revision":1,"request":{"api_version":1,"edits":[
                    {"op":"set","node":node,"input":"value","value":1e300}
                ]}}),
            );
            assert_eq!(extreme["isError"], json!(true), "{extreme}");
            let payload: Value =
                serde_json::from_str(extreme["content"][0]["text"].as_str().unwrap()).unwrap();
            assert_eq!(payload["code"], "tool_error");
            assert!(extreme.get("structuredContent").is_none());
            assert_eq!(workspace.graph, before);
            assert_eq!(workspace.revision, 1);
            assert!(workspace.evaluated.is_some());
        }
        let retry = call(
            &mut workspace,
            "agent_edit",
            json!({"project":project,"revision":1,"request":{"api_version":1,"edits":[
                {"op":"move","node":node,"position":[1000000,-1000000]}
            ]}}),
        );
        assert_eq!(retry["isError"], json!(false), "{retry}");
        assert_eq!(workspace.revision, 2);
        assert!(workspace.evaluated.is_none());
    }
}
