//! Both SolidCraft packages use the desktop project decoder, validation and engine.
use nodes::{
    engine::{Evaluation, Evaluator},
    model::Graph,
    persistence::{Project, decode_project},
};

pub fn read(bytes: &[u8]) -> Result<Project, String> {
    decode_project(bytes)
}

pub fn evaluate(graph: &Graph, cancel: &(dyn Fn() -> bool + Sync)) -> Result<Evaluation, String> {
    let result = Evaluator::default().evaluate(graph, cancel);
    if result.cancelled {
        return Err("中止しました。".into());
    }
    Ok(result)
}
