// Independent, pinned-source review fixture; no package dependencies or runtime integration.
// See docs/development/MCP_REGISTRY_SOURCE_AUDIT.md.
import {execFileSync} from "node:child_process";

function audit(source) {
  // Deliberately scoped to the #1162 source layout, not a general Rust parser.
  const clean = source.replace(/^\s*\/\/[^\n]*$/gm, "");
  const compact = s => s.replace(/\s+/g, "");
  let checks = 0;
  function check(ok, label) { checks++; if (!ok) throw new Error(label); }
  function section(start, end) {
    const a = clean.indexOf(start), b = clean.indexOf(end, a + start.length);
    check(a >= 0 && b > a, "missing source section: " + start);
    return clean.slice(a, b);
  }
  function has(text, snippet, label) {
    check(compact(text).includes(compact(snippet)), label);
  }
  const rows = [
    ["agent_catalog", "Page of permitted native node types and inputs.", 'object(json!({"offset":offset}), &[])', "true", "CatalogPage", ["graph_api::catalog()", ".skip(page.offset)", ".take(PAGE)"]],
    ["agent_status", "Get the explicit local workspace handle and its revision.", 'object(json!({}), &[])', "true", "EmptyArgs", ['"project": self.project', '"revision": self.revision', '"persistent": false']],
    ["agent_graph", "Page of nodes, parameters and connections at a revision.", "page_schema.clone()", "true", "GraphPage", ["self.verify(&arg.project, arg.revision)?", ".map(node_json)", ".skip(arg.offset)"]],
    ["agent_node", "Read a native node and its parameters.", "node_schema.clone()", "true", "NodeArg", ["self.verify(&arg.project, arg.revision)?", "self.graph.node(node_id(&arg.node)?)", "node_json(node)"]],
    ["agent_evaluate", "Evaluate the named workspace revision; no file is written.", "revision_schema", "true", "Revision", ["graph_api::evaluate(&self.graph", "self.evaluated = Some(evaluation)", '"manufacturability_verified": false']],
    ["agent_errors", "Page of errors from the current evaluated revision.", "page_schema", "true", "GraphPage", ["self.evaluation()?", ".as_ref().err()", ".skip(arg.offset)"]],
    ["agent_geometry", "Get output types, mesh counts and sampled point/curve/mesh bounds; not geometry certification.", "node_schema.clone()", "true", "NodeArg", ["CadValue::Mesh(mesh)", "CadValue::Point(point)", "CadValue::Curve(curve)", '"sampled_bounds": bounds', '"manufacturability_verified": false']],
    ["agent_preview", "Evaluate a temporary revision-bound edit and return diff and diagnostics without saving.", "edit_schema()", "true", "EditArg", ["let mut candidate = base.clone()", "graph_api::apply(&mut candidate.graph", "nodes::project_diff::compare", '"applied":false', '"snapshot_unchanged":true']],
    ["agent_edit", "Commit one atomic native edit batch to the in-memory graph; requires current revision.", "edit_schema()", "false", "EditArg", ["if !self.permissions.edit", "graph_api::apply(&mut candidate", "budget.commit()?", "self.graph = candidate", "self.revision = revision"]],
    ["agent_export_3mf", "Return bounded 3MF bytes as hex; never writes a file.", "node_schema", "true", "NodeArg", ["if !self.permissions.export", "stl_export::encode_3mf(&bodies)?", "MAX_EXPORT_BYTES", '"encoding": "hex"', '"file_written": false']],
  ];
  const expected = rows.map(r => r[0]).sort().join(",");
  const declaration = section("\nfn tools(", "\nfn available(");
  const handlers = section("    fn call(&mut self,", "\nfn node_json(");
  const gates = section("\nfn available(", "\nfn rpc_error(");
  const definitions = [...declaration.matchAll(/\btool\(\s*"([^"]+)"\s*,\s*"([^"]+)"\s*,\s*([\s\S]*?)\s*,\s*(true|false)\s*,?\s*\)/g)];
  const arms = [...handlers.matchAll(/^\s{12}"([^"]+)"\s*=>\s*\{/gm)];
  const gatedNames = [...gates.matchAll(/"([^"]+)"/g)].map(m => m[1]);
  for (const [label,names] of [["registry",definitions.map(m=>m[1])],["dispatch",arms.map(m=>m[1])],["availability",gatedNames]]) {
    check(names.sort().join(",") === expected, label + ": missing, duplicate, or unexpected name");
  }
  const defaultNames = rows.slice(0,8).map(r=>'"'+r[0]+'"').join("|");
  has(gates, defaultNames+"=>true,", "default availability");
  has(gates, '"agent_edit"=>permissions.edit,', "edit availability");
  has(gates, '"agent_export_3mf"=>permissions.export,', "export availability");
  has(gates, "_=>false,", "unknown tool must not be available");
  has(declaration, 'if permissions.edit { result.push(tool("agent_edit",', "edit listing gate");
  has(declaration, 'if permissions.export { result.push(tool("agent_export_3mf",', "export listing gate");
  for (const [name, description, schema, readonly, type, witnesses] of rows) {
    const d = definitions.find(m=>m[1]===name);
    check(d[2]===description, name+": reviewed description changed");
    check(compact(d[3])===compact(schema), name+": schema binding changed");
    check(d[4]===readonly, name+": readOnlyHint changed");
    const index = arms.findIndex(m=>m[1]===name);
    const body = handlers.slice(arms[index].index, arms[index+1]?.index ?? handlers.length);
    has(body, ": "+type+" = decode(args)?", name+": argument decoder");
    for (const witness of witnesses) has(body, witness, name+": missing handler witness "+witness);
  }
  for (const snippet of [
    'let project = json!({"type":"string","minLength":1,"maxLength":128});',
    'let revision = json!({"type":"integer","minimum":0});',
    'let offset = json!({"type":"integer","minimum":0});',
    'let node = json!({"type":"string","pattern":"^(0|[1-9][0-9]{0,19})$"});',
    'let revision_schema=object(json!({"project":project,"revision":revision}), &["project","revision"],);',
    'let page_schema=object(json!({"project":project,"revision":revision,"offset":offset}), &["project","revision"],);',
    'let node_schema=object(json!({"project":project,"revision":revision,"node":node}), &["project","revision","node"],);',
  ]) has(declaration, snippet, "schema construction: "+snippet);
  const object = section("\nfn object(", "\nfn edit_schema(");
  has(object, 'json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})', "closed object schema");
  const edit = section("\nfn edit_schema(", "\nfn tool(");
  has(edit, 'object(json!({"project":{"type":"string","minLength":1,"maxLength":128},"revision":{"type":"integer","minimum":0},"request":object(json!({"api_version":{"const":graph_api::API_VERSION},"edits":{"type":"array","minItems":1,"maxItems":MAX_EDITS,"items":{"oneOf":variants}}}),&["api_version","edits"])}),&["project","revision","request"],)', "edit request/root required fields");
  const structs = section("#[derive(Deserialize)]", "\nfn decode<");
  for (const snippet of [
    '#[serde(deny_unknown_fields)] struct CatalogPage { #[serde(default)] offset: usize, }',
    '#[serde(deny_unknown_fields)] struct EmptyArgs {}',
    '#[serde(deny_unknown_fields)] struct Revision { project: String, revision: u64, }',
    '#[serde(deny_unknown_fields)] struct GraphPage { project: String, revision: u64, #[serde(default)] offset: usize, }',
    '#[serde(deny_unknown_fields)] struct NodeArg { project: String, revision: u64, node: String, }',
    '#[serde(deny_unknown_fields)] struct EditArg { project: String, revision: u64, request: Value, }',
  ]) has(structs, snippet, "argument struct: "+snippet);
  const tool = section("\nfn tool(", "\nfn output_schema(");
  has(tool, '"name": name, "description": description, "inputSchema": schema', "wire definition fields");
  const node = section("\nfn node_json(", "\nfn object(");
  has(node, '"params": node.params, "inputs": inputs', "graph/node readback");
  const rpc = section("\nfn dispatch_call(", "\nfn ");
  has(rpc, '"tools/list" =>', "list endpoint");
  has(rpc, '"tools":tools(workspace.permissions)', "list uses gated registry");
  has(rpc, 'if !available(name, workspace.permissions)', "call checks same availability");
  has(rpc, "workspace.call(name, args, budget)", "call dispatches");
  return {tools:rows.length, defaultTools:8, optionalTools:2, checks};
}

function negativeFixtures(source) {
  const edits = [
    ["description", "Page of permitted native node types and inputs.", "All native node types."],
    ["registry name", '"agent_catalog",\n            "Page', '"agent_unimplemented",\n            "Page'],
    ["permission", '"agent_edit" => permissions.edit,', '"agent_edit" => true,'],
    ["dispatch", '"agent_geometry" => {', '"agent_not_implemented" => {'],
    ["schema required", '&["project", "revision", "node"],\n    );', '&["project", "revision"],\n    );'],
    ["decoder", "let arg: NodeArg = decode(args)?;", "let arg: Revision = decode(args)?;"],
    ["extra non-prefixed tool", "    result\n}\n\nfn available(", '    result.push(tool("invented", "Not implemented", object(json!({}), &[]), true));\n    result\n}\n\nfn available('],
    ["handler witness", "stl_export::encode_3mf(&bodies)?", "unimplemented!()"],
  ];
  for (const [label,before,after] of edits) {
    if (!source.includes(before)) throw new Error("mutation anchor changed: "+label);
    let rejected = false;
    try { audit(source.replace(before,after)); } catch (_) { rejected=true; }
    if (!rejected) throw new Error("negative fixture accepted: "+label);
  }
  return edits.length;
}

const sha = process.argv[2];
if (!/^[0-9a-f]{40}$/.test(sha ?? "") || process.argv.length !== 3) {
  console.error("Usage: node scripts/audit_mcp_registry_source.mjs <exact-commit-sha>");
  process.exit(2);
}
try {
  const source = execFileSync("git", ["show", sha + ":src/bin/nodes-agent.rs"], {encoding:"utf8", maxBuffer:4*1024*1024, stdio:["ignore","pipe","pipe"]});
  console.log(JSON.stringify({sha, mode:"static-source-only", ...audit(source), negativeFixtures:negativeFixtures(source), runtimeVerified:false}));
} catch (error) {
  console.error("BLOCKED or definition mismatch: " + error.message);
  process.exitCode = 1;
}
