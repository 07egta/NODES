use super::*;
use crate::model::{Graph, NodeId, NodeKind};
use std::sync::atomic::AtomicUsize;

fn bound(lower: f64, upper: f64) -> Bound {
    Bound { lower, upper }
}

fn observation(objectives: Vec<f64>, constraints: Vec<f64>) -> Result<Observation, String> {
    Ok(Observation {
        objectives,
        constraints,
    })
}

#[test]
fn shifted_sphere_accuracy_and_exact_seed_replay() {
    let config = SearchConfig {
        bounds: vec![bound(-5., 5.), bound(-5., 5.)],
        seed: 0,
        ..Default::default()
    };
    let sphere = |x: &[f64], _: &(dyn Fn() -> bool + Sync)| {
        observation(vec![(x[0] - 2.7).powi(2) + (x[1] + 1.4).powi(2)], vec![])
    };
    let a = search(&config, &|| false, sphere).unwrap();
    let b = search(&config, &|| false, sphere).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.evaluations, config.evaluation_budget);
    assert_eq!(a.failed, 0);
    assert!(a.population.len() <= config.population);
    assert!(a.pareto_front[0].objectives[0] < 1e-4);
    assert!(
        a.history
            .windows(2)
            .all(|w| { w[1].ideal.as_ref().unwrap()[0] <= w[0].ideal.as_ref().unwrap()[0] })
    );
    let different = search(&SearchConfig { seed: 1, ..config }, &|| false, sphere).unwrap();
    assert_ne!(a, different);
}

#[test]
fn constrained_maximum_and_equality_feasibility() {
    let config = SearchConfig {
        bounds: vec![bound(0., 1.)],
        objectives: vec![Direction::Maximize],
        constraints: vec![Constraint {
            relation: Relation::AtMost,
            target: 0.6,
            tolerance: 0.,
            scale: 1.,
        }],
        ..Default::default()
    };
    let report = search(&config, &|| false, |x, _| {
        observation(vec![x[0]], vec![x[0]])
    })
    .unwrap();
    assert!(!report.pareto_front.is_empty());
    let best = &report.pareto_front[0];
    assert!(best.genes[0] <= 0.6);
    assert!(best.genes[0] > 0.599);
    let equality = Constraint {
        relation: Relation::Equal,
        target: 0.5,
        tolerance: 0.01,
        scale: 1.,
    };
    assert_eq!(equality.violation(0.5), 0.);
    assert!(equality.violation(0.52) > 0.);
    let lower = Constraint {
        relation: Relation::AtLeast,
        target: 0.25,
        tolerance: 0.,
        scale: 1.,
    };
    assert_eq!(lower.violation(0.3), 0.);
    assert!(lower.violation(0.2) > 0.);
    assert!(
        Constraint {
            relation: Relation::AtMost,
            target: 0.,
            tolerance: 0.,
            scale: f64::MAX,
        }
        .violation(f64::from_bits(1))
            > 0.
    );
}

#[test]
fn mixed_direction_pareto_preserves_tradeoffs_and_extremes() {
    let config = SearchConfig {
        bounds: vec![bound(0., 1.)],
        objectives: vec![Direction::Minimize, Direction::Maximize],
        population: 24,
        generations: 20,
        evaluation_budget: 480,
        ..Default::default()
    };
    let report = search(&config, &|| false, |x, _| {
        observation(vec![x[0], x[0]], vec![])
    })
    .unwrap();
    let f = &report.pareto_front;
    assert_eq!(
        report,
        search(&config, &|| false, |x, _| {
            observation(vec![x[0], x[0]], vec![])
        })
        .unwrap()
    );
    assert_eq!(f.len(), config.population);
    assert!(f.iter().any(|a| a.genes[0] == 0.));
    assert!(f.iter().any(|a| a.genes[0] == 1.));
    assert!(f.iter().any(|a| (0.4..0.6).contains(&a.genes[0])));
    assert!(
        f.iter()
            .all(|a| f.iter().all(|b| !dominates(b, a, &config.objectives)))
    );
}

#[test]
fn failed_candidates_count_against_exact_partial_budget() {
    let config = SearchConfig {
        bounds: vec![bound(-1., 1.)],
        population: 4,
        evaluation_budget: 7,
        ..Default::default()
    };
    let report = search(&config, &|| false, |x, _| {
        if x[0] == 0. {
            Err("singular candidate".into())
        } else if x[0] < 0. {
            observation(vec![f64::NAN], vec![])
        } else {
            observation(vec![x[0]], vec![])
        }
    })
    .unwrap();
    assert_eq!(report.reason, StopReason::EvaluationBudget);
    assert_eq!(report.evaluations, 7);
    assert_eq!(report.completed_generations, 1);
    assert_eq!(report.history.len(), 2);
    assert!(report.failed >= 2);
    assert!(report.last_failure.is_some());
    assert!(!report.pareto_front.is_empty());
    assert!(report.population.iter().all(|a| a.genes[0] > 0.));

    let failed = search(&config, &|| false, |_, _| Err("bad".into())).unwrap();
    assert_eq!(failed.failed, 7);
    assert!(failed.population.is_empty());
    assert!(failed.pareto_front.is_empty());
}

#[test]
fn cancellation_discards_inflight_result_and_deadline_is_distinct() {
    let config = SearchConfig {
        evaluation_budget: 8,
        ..Default::default()
    };
    let flag = AtomicBool::new(false);
    let calls = AtomicUsize::new(0);
    let report = search(&config, &|| flag.load(Ordering::Relaxed), |_, stop| {
        if calls.fetch_add(1, Ordering::Relaxed) == 1 {
            flag.store(true, Ordering::Relaxed);
            assert!(stop());
        }
        observation(vec![1.], vec![])
    })
    .unwrap();
    assert_eq!(report.reason, StopReason::Cancelled);
    assert_eq!(report.evaluations, 2);
    assert_eq!(report.interrupted, 1);
    assert_eq!(report.failed, 0);
    assert_eq!(report.population.len(), 1);
    assert_eq!(report.population[0].id, 0);

    let timed = search(
        &SearchConfig {
            time_limit: Some(Duration::ZERO),
            ..config.clone()
        },
        &|| false,
        |_, _| panic!("expired search must not evaluate"),
    )
    .unwrap();
    assert_eq!(timed.reason, StopReason::TimeLimit);
    assert_eq!(timed.evaluations, 0);

    let stopped = search(&config, &|| true, |_, _| panic!("cancelled")).unwrap();
    assert_eq!(stopped.reason, StopReason::Cancelled);
    assert_eq!(stopped.evaluations, 0);
}

#[test]
fn convergence_requires_feasible_front_and_settings_are_checked() {
    let config = SearchConfig {
        population: 4,
        convergence: Some(Convergence {
            patience: 3,
            tolerances: vec![0.],
        }),
        ..Default::default()
    };
    let stable = search(&config, &|| false, |_, _| observation(vec![5.], vec![])).unwrap();
    assert_eq!(stable.reason, StopReason::Converged);
    assert_eq!(stable.completed_generations, 4);
    assert_eq!(stable.evaluations, 16);

    let impossible = SearchConfig {
        constraints: vec![Constraint {
            relation: Relation::AtLeast,
            target: 1.,
            tolerance: 0.,
            scale: 1.,
        }],
        generations: 5,
        ..config.clone()
    };
    let no_front = search(&impossible, &|| false, |_, _| {
        observation(vec![5.], vec![0.])
    })
    .unwrap();
    assert_eq!(no_front.reason, StopReason::GenerationLimit);
    assert!(no_front.pareto_front.is_empty());
    assert!(no_front.population.iter().all(|c| c.violation > 0.));

    for invalid in [
        SearchConfig {
            bounds: vec![bound(f64::NAN, 1.)],
            ..config.clone()
        },
        SearchConfig {
            bounds: vec![bound(-f64::MAX, f64::MAX)],
            ..config.clone()
        },
        SearchConfig {
            population: 129,
            ..config.clone()
        },
        SearchConfig {
            evaluation_budget: 0,
            ..config.clone()
        },
        SearchConfig {
            objectives: vec![],
            ..config
        },
    ] {
        assert!(search(&invalid, &|| false, |_, _| panic!("invalid")).is_err());
    }
}

fn node(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

#[test]
fn connected_native_graph_quadratic_and_constraint_leave_original_untouched() {
    let mut graph = Graph::default();
    let x = node(&mut graph, NodeKind::Number);
    let offset = node(&mut graph, NodeKind::Subtract);
    graph
        .node_mut(offset)
        .unwrap()
        .params
        .insert("b".into(), 2.5);
    let square = node(&mut graph, NodeKind::Multiply);
    graph.connect(x, offset, "a").unwrap();
    graph.connect(offset, square, "a").unwrap();
    graph.connect(offset, square, "b").unwrap();
    let problem = GraphProblem {
        variables: vec![x],
        objectives: vec![square],
        constraints: vec![x],
    };
    let config = SearchConfig {
        bounds: vec![bound(0., 4.)],
        constraints: vec![Constraint {
            relation: Relation::AtMost,
            target: 2.,
            tolerance: 0.,
            scale: 1.,
        }],
        ..Default::default()
    };
    let before = graph.clone();
    let a = optimize_graph(&graph, &problem, &config, &|| false).unwrap();
    let b = optimize_graph(&graph, &problem, &config, &|| false).unwrap();
    assert_eq!(a, b);
    assert_eq!(graph, before);
    assert_eq!(a.pareto_front[0].genes, vec![2.]);
    assert_eq!(a.pareto_front[0].objectives, vec![0.25]);
    assert_eq!(a.pareto_front[0].constraints, vec![2.]);

    let bad = GraphProblem {
        variables: vec![offset],
        ..problem
    };
    assert!(optimize_graph(&graph, &bad, &config, &|| false).is_err());
}

#[test]
fn native_graph_failure_and_nonscalar_output_are_not_fitness_values() {
    let mut graph = Graph::default();
    let x = node(&mut graph, NodeKind::Number);
    let divide = node(&mut graph, NodeKind::Divide);
    graph
        .node_mut(divide)
        .unwrap()
        .params
        .insert("a".into(), 1.);
    graph.connect(x, divide, "b").unwrap();
    let problem = GraphProblem {
        variables: vec![x],
        objectives: vec![divide],
        constraints: vec![],
    };
    let config = SearchConfig {
        bounds: vec![bound(-1., 1.)],
        population: 4,
        evaluation_budget: 4,
        ..Default::default()
    };
    let report = optimize_graph(&graph, &problem, &config, &|| false).unwrap();
    assert!(report.failed >= 1);
    assert!(!report.population.is_empty());
    assert!(report.population.iter().all(|c| c.genes[0] != 0.));

    let range = node(&mut graph, NodeKind::Range);
    graph
        .node_mut(range)
        .unwrap()
        .params
        .insert("count".into(), 4.);
    let nonscalar = GraphProblem {
        objectives: vec![range],
        ..problem
    };
    let report = optimize_graph(&graph, &nonscalar, &config, &|| false).unwrap();
    assert_eq!(report.failed, 4);
    assert!(report.pareto_front.is_empty());
}

#[test]
fn duplicate_objective_crowding_uses_gene_spread_instead_of_attempt_id() {
    let candidate = |id, gene| Candidate {
        id,
        genes: vec![gene],
        objectives: vec![3.],
        constraints: Vec::new(),
        violation: 0.,
    };
    let pop = vec![
        candidate(0, 0.4),
        candidate(1, 0.45),
        candidate(2, 0.5),
        candidate(3, 0.55),
        candidate(4, 0.0),
        candidate(5, 0.25),
        candidate(6, 0.75),
        candidate(7, 1.0),
    ];
    let survivors = select(pop, 4, &[Direction::Minimize]);
    let genes: Vec<f64> = survivors
        .iter()
        .map(|candidate| candidate.genes[0])
        .collect();
    assert!(genes.contains(&0.0), "{genes:?}");
    assert!(genes.contains(&1.0), "{genes:?}");
    assert!(
        genes.iter().any(|&gene| (0.0..1.0).contains(&gene)),
        "{genes:?}"
    );
}

#[test]
fn partial_duplicate_objective_crowding_uses_gene_spread_without_touching_distinct() {
    let candidate = |id, gene, objective| Candidate {
        id,
        genes: vec![gene],
        objectives: vec![objective],
        constraints: Vec::new(),
        violation: 0.,
    };
    let pop = vec![
        candidate(0, 0.0, 0.),
        candidate(1, 0.1, 1.),
        candidate(2, 0.2, 1.),
        candidate(3, 0.5, 1.),
        candidate(4, 0.8, 1.),
        candidate(5, 1.0, 2.),
    ];
    let front: Vec<usize> = (0..pop.len()).collect();
    let mut distance = vec![0.; pop.len()];
    crowding(&pop, &front, 1, &mut distance);
    assert_eq!(distance[1], 0.5, "{distance:?}");
    assert_eq!(distance[4], 0.5, "{distance:?}");
    assert!(distance[2] > 0., "{distance:?}");
    assert!(distance[3] > distance[2], "{distance:?}");
}

#[test]
fn observed_graph_progress_and_verified_atomic_adoption() {
    let mut graph = Graph::default();
    let x = node(&mut graph, NodeKind::Number);
    let problem = GraphProblem {
        variables: vec![x],
        objectives: vec![x],
        constraints: vec![x],
    };
    let config = SearchConfig {
        bounds: vec![bound(0., 1.)],
        objectives: vec![Direction::Maximize],
        constraints: vec![Constraint {
            relation: Relation::AtMost,
            target: 0.5,
            tolerance: 0.,
            scale: 1.,
        }],
        population: 4,
        generations: 2,
        evaluation_budget: 7,
        ..Default::default()
    };
    let expected = graph.clone();
    let mut updates = Vec::new();
    let result = optimize_graph_observed(&graph, &problem, &config, &|| false, |p| {
        updates.push(p.clone());
    })
    .unwrap();
    assert_eq!(updates, result.history);
    assert_eq!(updates.len(), 2);
    assert_eq!(updates[0].evaluations, 4);
    assert_eq!(updates[1].evaluations, 7);
    assert_eq!(result.completed_generations, 1);
    let best = &result.pareto_front[0];
    assert_eq!(best.genes, vec![0.5]);
    assert_eq!(best.objectives, vec![0.5]);
    let mut forged = best.clone();
    forged.genes[0] = 1.;
    assert!(
        apply_graph_candidate(&mut graph, &expected, &problem, &config, &forged, &|| false)
            .is_err()
    );
    assert_eq!(graph, expected);
    forged = best.clone();
    forged.objectives[0] = 0.;
    assert!(
        apply_graph_candidate(&mut graph, &expected, &problem, &config, &forged, &|| false)
            .is_err()
    );
    assert_eq!(graph, expected);
    assert!(
        apply_graph_candidate(&mut graph, &expected, &problem, &config, best, &|| true).is_err()
    );
    assert_eq!(graph, expected);
    apply_graph_candidate(&mut graph, &expected, &problem, &config, best, &|| false).unwrap();
    assert_eq!(graph.node(x).unwrap().params["value"], 0.5);
    let applied = graph.clone();
    assert!(
        apply_graph_candidate(&mut graph, &expected, &problem, &config, best, &|| false).is_err()
    );
    assert_eq!(graph, applied);
}

#[test]
fn observation_can_cancel_after_a_complete_batch() {
    let config = SearchConfig {
        population: 4,
        ..Default::default()
    };
    let flag = AtomicBool::new(false);
    let mut progress = Vec::new();
    let report = search_observed(
        &config,
        &|| flag.load(Ordering::Relaxed),
        |x, _| observation(vec![x[0] * x[0]], vec![]),
        |p| {
            progress.push(p.clone());
            flag.store(true, Ordering::Relaxed);
        },
    )
    .unwrap();
    assert_eq!(report.reason, StopReason::Cancelled);
    assert_eq!(report.completed_generations, 1);
    assert_eq!(report.evaluations, 4);
    assert_eq!(report.interrupted, 0);
    assert_eq!(report.history, progress);
    assert_eq!(report.pareto_front[0].objectives, vec![0.]);
}
