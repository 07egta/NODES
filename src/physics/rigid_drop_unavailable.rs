//! Stand-in for `rigid_drop` in the WebAssembly engine, which leaves the rigid-body solver out.

#[allow(dead_code)] // Same fields as the native module, so its caller needs no cfg.
pub(crate) struct SphereDrop {
    pub start: [f64; 3],
    pub radius: f64,
    pub floor_z: f64,
    pub speed_x: f64,
    pub restitution: f64,
    pub duration: f64,
}

pub(crate) fn trajectory(
    _setup: SphereDrop,
    _cancel: &dyn Fn() -> bool,
) -> Result<Vec<[f64; 3]>, String> {
    Err("剛体の落下は、プラグイン版の計算エンジンでは使えません。".into())
}
