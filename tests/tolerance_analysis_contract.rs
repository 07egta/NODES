use nodes::tolerance_analysis::{
    Dependence, Dimension, Direction, Distribution, FitKind, Term, Unit, analyze, fit, monte_carlo,
};

fn dim(nominal: f64, lower: f64, upper: f64, unit: Unit) -> Dimension {
    Dimension {
        nominal,
        lower,
        upper,
        unit,
        distribution: Distribution::Uniform,
    }
}

fn term(dimension: Dimension, direction: Direction) -> Term {
    Term {
        dimension,
        direction,
    }
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-10, "{actual} != {expected}");
}

#[test]
fn asymmetric_chain_with_subtraction_and_mixed_units() {
    // 20 + 10 - 25.4 = 4.6; deviations [-.3,-.4,-.508], [.2,.6,.254].
    let chain = [
        term(dim(20.0, -0.3, 0.2, Unit::Mm), Direction::Add),
        term(dim(1.0, -0.04, 0.06, Unit::Cm), Direction::Add),
        term(dim(1.0, -0.01, 0.02, Unit::Inch), Direction::Subtract),
    ];
    let stack = analyze(&chain, Dependence::Independent).unwrap();
    close(stack.worst_case.nominal_mm, 4.6);
    close(stack.worst_case.min_mm, 3.392);
    close(stack.worst_case.max_mm, 5.654);
    let rss = stack.rss.unwrap();
    close(rss.lower_deviation_mm, -(0.09_f64 + 0.16 + 0.258064).sqrt());
    close(rss.upper_deviation_mm, (0.04_f64 + 0.36 + 0.064516).sqrt());
    for mode in [Dependence::Unspecified, Dependence::Correlated] {
        let result = analyze(&chain, mode).unwrap();
        assert_eq!(result.worst_case, stack.worst_case);
        assert!(result.rss.is_none());
        assert!(monte_carlo(&chain, mode, 100, 7, &|| false).is_err());
    }
}

#[test]
fn hole_shaft_limits_and_boundary() {
    let hole = dim(10.0, 0.0, 0.04, Unit::Mm);
    let shaft = dim(9.98, -0.02, 0.0, Unit::Mm);
    let result = fit(hole, shaft, Dependence::Unspecified).unwrap();
    assert_eq!(result.kind, FitKind::Clearance);
    close(result.clearance.worst_case.min_mm, 0.02);
    close(result.clearance.worst_case.max_mm, 0.08);
    let tight = dim(10.1, -0.01, 0.0, Unit::Mm);
    assert_eq!(
        fit(hole, tight, Dependence::Independent).unwrap().kind,
        FitKind::Interference
    );
    let exact = dim(10.0, 0.0, 0.0, Unit::Mm);
    assert_eq!(
        fit(exact, exact, Dependence::Independent).unwrap().kind,
        FitKind::TransitionOrLine
    );
    assert!(
        fit(
            dim(1.0, -1.0, 0.0, Unit::Mm),
            shaft,
            Dependence::Independent
        )
        .is_err()
    );
}

#[test]
fn uniform_reproducibility_and_analytic_moments() {
    let chain = [term(dim(10.0, -1.0, 3.0, Unit::Mm), Direction::Add)];
    let run = || monte_carlo(&chain, Dependence::Independent, 50_000, 42, &|| false).unwrap();
    let a = run();
    assert_eq!(a, run());
    assert!(a.min_deviation_mm >= -1.0 && a.max_deviation_mm <= 3.0);
    assert!((a.mean_deviation_mm - 1.0).abs() < 0.025);
    assert!((a.population_stddev_mm - (4.0_f64 / 3.0).sqrt()).abs() < 0.025);
    let one = monte_carlo(&chain, Dependence::Independent, 1, 42, &|| false).unwrap();
    close(one.mean_deviation_mm, 1.9662595150872932);
    close(one.population_stddev_mm, 0.0);
}

#[test]
fn invalid_inputs_limits_cancellation_and_unspecified_distribution() {
    for d in [
        dim(f64::NAN, 0.0, 0.0, Unit::Mm),
        dim(10.0, 0.01, 0.0, Unit::Mm),
        dim(10.0, -1.0, f64::INFINITY, Unit::Mm),
        dim(1e12, -1e-10, 0.0, Unit::Mm),
    ] {
        assert!(analyze(&[term(d, Direction::Add)], Dependence::Independent).is_err());
    }
    assert!(analyze(&[], Dependence::Independent).is_err());
    let mut d = dim(1.0, -0.1, 0.1, Unit::Mm);
    d.distribution = Distribution::Unspecified;
    let chain = [term(d, Direction::Add)];
    assert!(
        !analyze(&chain, Dependence::Independent)
            .unwrap()
            .all_distributions_specified
    );
    assert!(monte_carlo(&chain, Dependence::Independent, 10, 0, &|| false).is_err());
    let zero = [term(dim(2.0, 0.0, 0.0, Unit::Mm), Direction::Add)];
    let run = monte_carlo(&zero, Dependence::Independent, 10, 0, &|| false).unwrap();
    assert_eq!(run.population_stddev_mm, 0.0);
    assert_eq!(run.mean_deviation_mm, 0.0);
    assert!(monte_carlo(&zero, Dependence::Independent, 10, 0, &|| true).is_err());
    assert!(monte_carlo(&zero, Dependence::Independent, 100_001, 0, &|| false).is_err());
}
