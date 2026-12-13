# Scalar Expression parser contract

Base audited: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Open draft #859 owns lazy conditional evaluation; its inspected patch does not edit normalization or primary parsing. This change does not implement its functions or edit its branch.

## Audit

- Existing arithmetic precedence: additive, multiplicative (including remainder), unary, right-associative powers and primary expressions; exponentiation binds tighter than leading unary minus. Preserve those contracts.
- Existing variables are exactly x/y/z/w (case-insensitive); constants pi/e, now also the displayed symbol π. No custom variables, implicit multiplication, strings, typed values, statements, or external execution.
- Existing allowlisted functions and checked evaluation are retained. Both AST and compiled IR are tested against independent expected values, not only against each other.
- Normalize Unicode minus before tokenizing so a negative scientific exponent and a negative arithmetic operand behave consistently. Existing nonfinite literal rejection and all shared numerical operations are untouched.
- Improve empty, missing and separator diagnostics for function calls. The same parser is used by direct numeric entry with its existing unit and variable restrictions; normalization/diagnostic improvements also apply there.
- Source, token/node and recursive-depth limits remain unchanged. Reject statements, accessors and unknown calls rather than broadening the evaluator.

Grasshopper documents a single-line Expression editor (https://www.grasshopper3d.com/notes/index/show?noteKey=What_is_an_Expression%3F) and display/evaluator syntax rewriting (https://developer.rhino3d.com/api/grasshopper/html/Methods_T_Grasshopper_Kernel_Expressions_GH_ExpressionSyntaxWriter.htm). Its full typed language and editable variable ports are broader than NODES's scalar subset. No full GH1 equivalence or live Rhino differential execution is claimed.

## Verification

Run `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, and `cargo test --all-targets --locked` on the exact candidate. Focused test: `cargo test --locked --test expression_parser_contract`.

Local Rust tools and GitHub DNS were unavailable during authoring. Tests are not yet executed locally; record actual Actions run and checkout SHA separately from the commit, and never infer success from a different SHA.
