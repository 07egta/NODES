# Grasshopper migration assistance

Refs #261 and #405 (coverage gaps only; neither is closed by this change). This
uses the existing GHX inspector and strict converter without changing the parser,
registry, node implementations, Data Tree, graph evaluation, or project format.

```text
nodes-cli migration-ghx INPUT.ghx MIGRATION.json
```

The command writes an inert, versioned sidecar, even when the strict converter
refuses a structurally inspectable archive. It never creates or evaluates a
partial native graph, runs scripts, loads plugins, or chooses a replacement
automatically. Malformed or unsupported archives fail without replacing the old
output. Existing 8 MiB input and 64 MiB serialized-output bounds apply.
For binary .gh files, save as .ghx in Grasshopper first.

## Reading the report

- `source` is the original inspection report with object/port GUIDs, positions,
  settings, ordered wires (including unresolved wires), and exact UTF-8 XML.
- `nodes` references `source.objects` by original index and instance GUID.
  `placeholder` means the converter has no component GUID mapping. These are
  inert report objects, not executable canvas nodes. `candidate_only` means a
  GUID mapping exists but no verified native ID is available. In either case all
  original data remains in the report.
- Candidates use existing GUID mappings, then exact normalized component-name
  matches against existing library labels and kind names (maximum four,
  with the full match count). Names, ports, and types do not prove equivalence.
  No matching based on arbitrary nicknames, and no name-based substitutions.
- `inputs` and `outputs` identify archived ports by GUID and index. Potential
  input keys from a unique name match are explicitly unconfirmed; unknown
  output contracts are not guessed. On strict conversion success, native IDs
  and actual upstream IDs are shown when the converter's ordering contract
  is verified. Generated MergeTree helpers are separately listed.
- `library_dependencies` groups nonzero library GUIDs with affected object
  indices. Availability is unknown: an external ID alone cannot prove a
  plugin is missing. No plugin code is loaded.
- `conversion_error`, per-object warnings and global warnings distinguish
  non-transferred metadata and refused conversion from preserved source.
  Slider UI settings, groups, panels, toggles and arbitrary unsupported
  settings are not claimed as native equivalents.
- `structural_conversion_succeeded` is not numerical parity. No evaluation
  or approximation is performed. Review manual suggestions, tree behavior,
  units and geometry before using the existing `convert-ghx` command, which
  evaluates before saving.

## Scope and verification

Main inspected at `b6adb9e7688104acc1971ac87c617ca8b9fc0699`; #155 and #392
provided existing inspection and ordered-wire conversion, #857 owns parser-side
port fixes, #948 owns registry/coverage auditing. This is a separate report layer.
Tests cover native correspondence, generated helper ordering, unknown component
and library retention, unresolved wires, invalid correspondence, and the writer
limit. Rust tooling and direct Git access were unavailable locally; CI must
verify fmt/check/Clippy/tests. No real Rhino/GH equivalence was measured.
