//! Typed tool boundary for the existing experimental PortProject API.
use super::*;
use nodes::multi_port::{
    PRIMARY_PORT, PortEvaluator, PortId, PortProject, PortRef, declared_outputs,
};

const PATH_LIMIT: usize = 256;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    node: String,
    port: PortId,
}

impl Endpoint {
    fn resolve(self) -> Result<PortRef, String> {
        Ok(PortRef {
            node: node_id(&self.node)?,
            port: self.port,
        })
    }
}

fn required_endpoint<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Endpoint>, D::Error> {
    Option::deserialize(deserializer)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectArg {
    project: String,
    revision: u64,
    to: String,
    input: String,
    #[serde(deserialize_with = "required_endpoint")]
    expected: Option<Endpoint>,
    #[serde(deserialize_with = "required_endpoint")]
    from: Option<Endpoint>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OutputArg {
    project: String,
    revision: u64,
    node: String,
    port: PortId,
    #[serde(default)]
    branch_offset: usize,
    #[serde(default)]
    item_offset: usize,
}

pub(super) fn is_tool(name: &str) -> bool {
    matches!(
        name,
        "agent_port_graph" | "agent_port_output" | "agent_port_connect"
    )
}

fn document(ws: &Workspace) -> Result<PortProject, String> {
    match &ws.tagged {
        Some(doc) => Ok(doc.clone()),
        None => PortProject::from_legacy(Project::new("Agent ports", ws.graph.clone())),
    }
}

fn endpoint_json(source: PortRef) -> Value {
    json!({"node":source.node.to_string(),"port":source.port})
}

pub(super) fn call(
    ws: &mut Workspace,
    name: &str,
    args: Value,
    budget: &Budget,
) -> Result<Value, String> {
    match name {
        "agent_port_graph" => {
            let arg: GraphPage = decode(args)?;
            ws.verify(&arg.project, arg.revision)?;
            let doc = document(ws)?;
            let total = doc.project.graph.nodes.len();
            let mut nodes = Vec::new();
            for node in doc.project.graph.nodes.iter().skip(arg.offset).take(PAGE) {
                budget.check()?;
                let inputs: Vec<_> = doc
                    .wires
                    .iter()
                    .filter(|wire| wire.to == node.id)
                    .map(|wire| json!({"input":wire.input,"from":endpoint_json(wire.from)}))
                    .collect();
                nodes.push(json!({
                    "id":node.id.to_string(),"kind":node.kind,"disabled":node.off,
                    "outputs":declared_outputs(node.kind),"inputs":inputs
                }));
            }
            Ok(json!({
                "revision":ws.revision,"total":total,"nodes":nodes,
                "next_offset":next_offset(arg.offset,nodes.len(),total)
            }))
        }
        "agent_port_connect" => {
            if !ws.permissions.edit {
                return Err("editing disabled by operator".into());
            }
            let arg: ConnectArg = decode(args)?;
            ws.verify(&arg.project, arg.revision)?;
            let to = node_id(&arg.to)?;
            let expected = arg.expected.map(Endpoint::resolve).transpose()?;
            let from = arg.from.map(Endpoint::resolve).transpose()?;
            let mut candidate = document(ws)?;
            let changed = candidate.replace_input_wire(expected, from, to, &arg.input)?;
            candidate.validate_safe(&[])?;
            budget.check()?;
            if !changed {
                return Ok(json!({"revision":ws.revision,"changed":false}));
            }
            let revision = ws.revision.checked_add(1).ok_or("revision exhausted")?;
            let legacy = if candidate
                .wires
                .iter()
                .all(|wire| wire.from.port == PRIMARY_PORT)
            {
                let project = candidate.to_legacy()?;
                validate_workspace(&project.graph)?;
                Some(project.graph)
            } else {
                None
            };
            budget.commit()?;
            if let Some(graph) = legacy {
                ws.graph = graph;
                ws.tagged = None;
            } else {
                ws.graph = Graph::default();
                ws.tagged = Some(candidate);
            }
            ws.revision = revision;
            ws.evaluated = None;
            Ok(json!({"revision":revision,"changed":true}))
        }
        "agent_port_output" => {
            let arg: OutputArg = decode(args)?;
            ws.verify(&arg.project, arg.revision)?;
            let source = PortRef {
                node: node_id(&arg.node)?,
                port: arg.port,
            };
            let doc = document(ws)?;
            let node = doc.project.graph.node(source.node).ok_or("unknown node")?;
            let output = declared_outputs(node.kind)
                .into_iter()
                .find(|port| port.id == source.port)
                .ok_or("unknown output port")?;
            let evaluation =
                PortEvaluator::default().evaluate_safe(&doc, &[source], &|| budget.stopped())?;
            budget.check()?;
            if evaluation.cancelled {
                return Err("evaluation cancelled".into());
            }
            let mut response = json!({
                "revision":ws.revision,"node":arg.node,"output":output,
                "state":"unavailable","error":null,"error_truncated":false,
                "branch_count":null,"item_count":null,"branch":null
            });
            match evaluation.outputs.get(&source) {
                None => {}
                Some(Err(error)) => {
                    response["state"] = json!("error");
                    response["error"] = json!(error.chars().take(512).collect::<String>());
                    response["error_truncated"] = json!(error.chars().nth(512).is_some());
                }
                Some(Ok(tree)) => {
                    response["state"] = json!("ok");
                    response["branch_count"] = json!(tree.branches.len());
                    response["item_count"] = json!(tree.item_count());
                    if let Some((path, items)) = tree.branches.iter().nth(arg.branch_offset) {
                        if path.len() > PATH_LIMIT {
                            return Err("branch path exceeds inspection limit".into());
                        }
                        if arg.item_offset > items.len() {
                            return Err("item offset outside branch".into());
                        }
                        let page: Vec<_> = items
                            .iter()
                            .skip(arg.item_offset)
                            .take(PAGE)
                            .map(|item| item_json(item, budget))
                            .collect::<Result<_, _>>()?;
                        response["branch"] = json!({
                            "offset":arg.branch_offset,"path":path,"total":items.len(),
                            "item_offset":arg.item_offset,"items":page,
                            "next_item_offset":next_offset(arg.item_offset,page.len(),items.len()),
                            "next_branch_offset":next_offset(arg.branch_offset,1,tree.branches.len())
                        });
                    } else if !tree.branches.is_empty()
                        || arg.branch_offset != 0
                        || arg.item_offset != 0
                    {
                        return Err("branch offset outside tree".into());
                    }
                }
            }
            budget.check()?;
            Ok(response)
        }
        _ => Err("unknown port tool".into()),
    }
}

fn item_json(item: &CadValue, budget: &Budget) -> Result<Value, String> {
    budget.check()?;
    match item {
        CadValue::Number(value) if value.is_finite() => {
            Ok(json!({"kind":"Number","representation":"value","value":value}))
        }
        CadValue::Point(point) if point.iter().all(|v| v.is_finite()) => {
            Ok(json!({"kind":"Point","representation":"value","value":point}))
        }
        CadValue::Number(_) | CadValue::Point(_) => Err("non-finite output value".into()),
        // Do not serialize arbitrary kernel internals or silently substitute a mesh.
        _ => Ok(json!({"kind":item.kind(),"representation":"summary","weight":item.weight()})),
    }
}

fn integer() -> Value {
    json!({"type":"integer","minimum":0})
}

fn port_id() -> Value {
    json!({"type":"integer","minimum":0,"maximum":u32::MAX})
}

fn node_schema() -> Value {
    json!({"type":"string","pattern":"^(0|[1-9][0-9]{0,19})$"})
}

fn endpoint_schema() -> Value {
    object(
        json!({"node":node_schema(),"port":port_id()}),
        &["node", "port"],
    )
}

fn nullable(schema: Value) -> Value {
    json!({"oneOf":[schema,{"type":"null"}]})
}

pub(super) fn port_schema() -> Value {
    object(
        json!({"id":port_id(),"label":{"type":"string"},"kind":{"type":"string"}}),
        &["id", "label", "kind"],
    )
}

fn page_offset() -> Value {
    nullable(integer())
}

pub(super) fn tools(permissions: Permissions) -> Vec<Value> {
    let project = json!({"type":"string","minLength":1,"maxLength":128});
    let revision = integer();
    let mut result = vec![
        tool(
            "agent_port_graph",
            "Page of authored nodes, declared output IDs and exact typed input connections.",
            object(
                json!({"project":project,"revision":revision,"offset":integer()}),
                &["project", "revision"],
            ),
            true,
        ),
        tool(
            "agent_port_output",
            "Evaluate one declared endpoint at the revision and read a bounded Data Tree page. Numbers and points are exact values; other geometry is summarized. Does not update legacy evaluation.",
            object(
                json!({"project":project,"revision":revision,"node":node_schema(),"port":port_id(),
                    "branch_offset":integer(),"item_offset":integer()}),
                &["project", "revision", "node", "port"],
            ),
            true,
        ),
    ];
    if permissions.edit {
        result.push(tool(
            "agent_port_connect",
            "Compare-and-replace an input connection. Explicit null expected/from means absent/disconnect. Secondary routes disable legacy graph operations until removed; add nodes first.",
            object(
                json!({"project":project,"revision":revision,"to":node_schema(),
                    "input":{"type":"string","minLength":1},
                    "expected":nullable(endpoint_schema()),"from":nullable(endpoint_schema())}),
                &["project", "revision", "to", "input", "expected", "from"],
            ),
            false,
        ));
    }
    result
}

pub(super) fn output_schema(name: &str) -> Value {
    let revision = integer();
    match name {
        "agent_port_graph" => {
            let wire = object(
                json!({"input":{"type":"string"},"from":endpoint_schema()}),
                &["input", "from"],
            );
            let node = object(
                json!({"id":node_schema(),"kind":{"type":"string"},"disabled":{"type":"boolean"},
                    "outputs":{"type":"array","items":port_schema()},
                    "inputs":{"type":"array","items":wire}}),
                &["id", "kind", "disabled", "outputs", "inputs"],
            );
            object(
                json!({"revision":revision,"total":integer(),"next_offset":page_offset(),
                    "nodes":{"type":"array","items":node,"maxItems":PAGE}}),
                &["revision", "total", "next_offset", "nodes"],
            )
        }
        "agent_port_connect" => object(
            json!({"revision":revision,"changed":{"type":"boolean"}}),
            &["revision", "changed"],
        ),
        "agent_port_output" => {
            let item = json!({"oneOf":[
                object(json!({"kind":{"const":"Number"},"representation":{"const":"value"},
                    "value":{"type":"number"}}), &["kind","representation","value"]),
                object(json!({"kind":{"const":"Point"},"representation":{"const":"value"},
                    "value":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}}}),
                    &["kind","representation","value"]),
                object(json!({"kind":{"enum":["Curve","Mesh","Surface","Solid","Brep","Cage","Gcode","Plane","Path","Null","Text"]},
                    "representation":{"const":"summary"},"weight":integer()}),
                    &["kind","representation","weight"])
            ]});
            let branch = object(
                json!({"offset":integer(),"path":{"type":"array","items":port_id(),"maxItems":PATH_LIMIT},
                    "total":integer(),"item_offset":integer(),
                    "items":{"type":"array","items":item,"maxItems":PAGE},
                    "next_item_offset":page_offset(),"next_branch_offset":page_offset()}),
                &[
                    "offset",
                    "path",
                    "total",
                    "item_offset",
                    "items",
                    "next_item_offset",
                    "next_branch_offset",
                ],
            );
            let mut schema = object(
                json!({"revision":revision,"node":node_schema(),"output":port_schema(),
                    "state":{"enum":["ok","error","unavailable"]},"error":nullable(json!({"type":"string","maxLength":512})),
                    "error_truncated":{"type":"boolean"},"branch_count":page_offset(),
                    "item_count":page_offset(),"branch":nullable(branch)}),
                &[
                    "revision",
                    "node",
                    "output",
                    "state",
                    "error",
                    "error_truncated",
                    "branch_count",
                    "item_count",
                    "branch",
                ],
            );
            schema["oneOf"] = json!([
                {"properties":{"state":{"const":"ok"},"error":{"type":"null"},
                    "error_truncated":{"const":false},"branch_count":integer(),"item_count":integer()}},
                {"properties":{"state":{"const":"error"},"error":{"type":"string"},
                    "branch_count":{"type":"null"},"item_count":{"type":"null"},"branch":{"type":"null"}}},
                {"properties":{"state":{"const":"unavailable"},"error":{"type":"null"},
                    "error_truncated":{"const":false},"branch_count":{"type":"null"},
                    "item_count":{"type":"null"},"branch":{"type":"null"}}}
            ]);
            schema
        }
        _ => unreachable!("not a port tool"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::NodeKind;

    fn fixture(edit: bool) -> (Workspace, String, String) {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        for (key, value) in [("x", 2.), ("y", 7.), ("z", 19.)] {
            graph
                .node_mut(source)
                .unwrap()
                .params
                .insert(key.into(), value);
        }
        graph
            .node_mut(target)
            .unwrap()
            .params
            .insert("b".into(), 100.);
        let mut ws = Workspace::new(
            graph,
            Permissions {
                edit,
                export: false,
            },
        )
        .unwrap();
        ws.project = "test".into();
        (ws, source.to_string(), target.to_string())
    }

    fn invoke(ws: &mut Workspace, name: &str, args: Value) -> Result<Value, String> {
        ws.call(name, args, &Budget::new())
    }

    fn connect(source: &str, target: &str, port: u32) -> Value {
        json!({"project":"test","revision":0,"to":target,"input":"a",
            "expected":null,"from":{"node":source,"port":port}})
    }

    #[test]
    fn exact_port_wiring_and_legacy_transition() {
        let (mut ws, source, target) = fixture(true);
        let output = |node: &str, port: u32, revision: u64| json!({"project":"test","revision":revision,"node":node,"port":port});
        for (port, value) in [(1, 2.), (2, 7.), (3, 19.)] {
            let result = invoke(&mut ws, "agent_port_output", output(&source, port, 0)).unwrap();
            assert_eq!(result["output"]["id"], port);
            assert_eq!(result["branch"]["items"][0]["value"], value);
        }
        assert!(invoke(&mut ws, "agent_port_output", output(&source, 99, 0)).is_err());
        assert!(invoke(&mut ws, "agent_port_connect", connect(&source, &target, 99)).is_err());
        assert_eq!(ws.revision, 0);
        let commit = invoke(&mut ws, "agent_port_connect", connect(&source, &target, 3)).unwrap();
        assert_eq!(commit["revision"], 1);
        let result = invoke(&mut ws, "agent_port_output", output(&target, 0, 1)).unwrap();
        assert_eq!(result["branch"]["items"][0]["value"], 119.);
        let graph = invoke(
            &mut ws,
            "agent_port_graph",
            json!({"project":"test","revision":1}),
        )
        .unwrap();
        assert_eq!(graph["nodes"][1]["inputs"][0]["from"]["port"], 3);
        assert!(
            invoke(
                &mut ws,
                "agent_evaluate",
                json!({"project":"test","revision":1})
            )
            .is_err()
        );
        assert!(invoke(&mut ws, "agent_port_connect", connect(&source, &target, 2)).is_err());
        let remove = json!({"project":"test","revision":1,"to":target,"input":"a",
            "expected":{"node":source,"port":3},"from":null});
        invoke(&mut ws, "agent_port_connect", remove).unwrap();
        assert!(ws.tagged.is_none());
        assert_eq!(ws.revision, 2);
        assert!(
            invoke(
                &mut ws,
                "agent_evaluate",
                json!({"project":"test","revision":2})
            )
            .is_ok()
        );
    }

    #[test]
    fn schema_registry_and_permission_contract() {
        let (mut ws, source, target) = fixture(false);
        let read_tools = super::tools(ws.permissions);
        assert_eq!(read_tools.len(), 2);
        assert!(!available("agent_port_connect", ws.permissions));
        assert!(invoke(&mut ws, "agent_port_connect", connect(&source, &target, 3)).is_err());
        let (mut ws, source, target) = fixture(true);
        let all = super::tools(ws.permissions);
        let schema = &all[2]["inputSchema"];
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(
            schema["properties"]["from"]["oneOf"][0]["properties"]["port"]["maximum"],
            u32::MAX
        );
        for key in ["expected", "from", "revision"] {
            assert!(schema["required"].as_array().unwrap().contains(&json!(key)));
        }
        let mut missing = connect(&source, &target, 3);
        missing.as_object_mut().unwrap().remove("expected");
        assert!(invoke(&mut ws, "agent_port_connect", missing).is_err());
        let mut wrong = connect(&source, &target, 3);
        wrong["from"]["port"] = json!("3");
        assert!(invoke(&mut ws, "agent_port_connect", wrong).is_err());
        assert_eq!(ws.revision, 0);
        let graph = invoke(
            &mut ws,
            "agent_port_graph",
            json!({"project":"test","revision":0}),
        )
        .unwrap();
        let schema = &all[0]["outputSchema"]["properties"]["nodes"]["items"]["properties"]["outputs"]
            ["items"];
        for key in schema["required"].as_array().unwrap() {
            assert!(
                graph["nodes"][0]["outputs"][0]
                    .get(key.as_str().unwrap())
                    .is_some()
            );
        }
        assert_eq!(graph["nodes"][0]["outputs"][3]["label"], "Z");
    }
}
