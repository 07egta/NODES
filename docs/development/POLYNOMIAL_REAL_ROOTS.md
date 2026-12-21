# Low-degree real polynomial roots

Baseline: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. The existing Root/MathSquareRoot/MathCubeRoot nodes compute powers, not polynomial roots. ScientificPolynomialFit estimates coefficients, not roots. Direct inspection of math_nodes.rs, gh_maths.rs, model.rs, scientific.rs, gh_nodes.rs, gh_extra.rs, gh_gaps.rs, gh_gaps2.rs and the recursive main tree did not identify a general polynomial-root API in the Maths layer. GitHub code search returned no matches even for known identifiers, so it was not relied on as exhaustive. Open title/body searches for polynomial, roots, quadratic, cubic, root solver and Maths found geometric root/refinement work (#843, #828, #1140) and unrelated math/science work (#974, #1187, #1173); no dedicated overlapping low-degree solver was identified. #1173 changes the node registry and scientific dispatch; this change does not.

## Contract

`nodes::polynomial_roots::solve_real_roots([a,b,c,d])` solves a*x^3+b*x^2+c*x+d=0. Exact zero leading coefficients alone lower the degree. A nonzero constant returns an empty list; the zero polynomial returns AllReal. Finite roots are ordered and carry algebraic multiplicity. Nonfinite inputs and unavailable finite representations are errors. If distinct roots cannot be separated at representable stationary-point samples, report UnresolvedDistinctRoots rather than invent multiplicity or silently discard a root.

The sign of each polynomial, derivative and discriminant is determined by exact integer products of the finite input binary64 mantissas with aligned powers of two. The quadratic and cubic discriminants determine the real root count; repeated roots are isolated through exact-sign linear equations. For distinct roots use monotonic derivative intervals and bisection over ordered finite IEEE-754 bit patterns. An exact zero constant is factored before interval separation; internal stationary points may round to zero, but a nonzero output root below the minimum subnormal is rejected. At most 64 bisection iterations per isolated root; adjacent endpoints are compared by exact absolute polynomial residual. Exponent alignment is bounded by binary64 range and at most five factors in a term. No shared geometry engine, sketch solver, complex-node code, Cargo dependencies, registry or evaluator changes.

This is a numerical API, not a new desktop node. No Grasshopper UI/serialization compatibility or certified root forward-error guarantee is claimed. For ill-conditioned cases where the root intervals cannot be separated using binary64 samples, failure is intentional. This implementation is not a performance optimization; exact-sign arithmetic incurs bounded allocations. No benchmark claim.

## Independent fixtures

`cargo test --locked --test polynomial_real_roots`

Analytic factorizations, multiplicities, exact degree reduction, close discriminant signs, coefficients at extreme scales, cancellation in quadratic roots, nonfinite inputs and unrepresentable roots; independent normalized Horner residual for finite results. Integer factorizations supply 165 deterministic cubic cases without using solver formulas. The tests avoid shared geometry and graph evaluation.

## Validation

Local container has no Rust toolchain and cannot resolve GitHub DNS. Rustfmt, cargo check, strict Clippy and Rust tests must be checked by the repository's existing Check workflow on the actual PR head/merge SHA; no success claimed at authoring time. Draft only, no merge.
