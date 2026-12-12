//! Rigid-sphere trajectory under gravity with an infinite, frictionless floor.
use crate::engine::cancelled;
use rapier3d_f64::parry::shape::Ball;
use rapier3d_f64::prelude::{
    BroadPhaseBvh, CCDSolver, CoefficientCombineRule, ColliderBuilder, ColliderSet,
    ImpulseJointSet, IntegrationParameters, IslandManager, MultibodyJointSet, NarrowPhase,
    PhysicsPipeline, RigidBodyBuilder, RigidBodySet, SharedShape, SoftBodySet, Vector,
};

const MILLIMETERS_PER_METER: f64 = 1000.0;
const GRAVITY: f64 = 9.80665;
const STEPS_PER_SECOND: f64 = 120.0;

pub(crate) struct SphereDrop {
    pub start: [f64; 3],
    pub radius: f64,
    pub floor_z: f64,
    pub speed_x: f64,
    pub restitution: f64,
    pub duration: f64,
}

pub(crate) fn trajectory(
    setup: SphereDrop,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<[f64; 3]>, String> {
    cancelled(cancel)?;
    let SphereDrop {
        start,
        radius,
        floor_z,
        speed_x,
        restitution,
        duration,
    } = setup;
    let [x, y, z] = start;
    if ![x, y, z, floor_z]
        .iter()
        .all(|value| value.is_finite() && value.abs() <= 1_000_000.0)
        || !(1.0..=10_000.0).contains(&radius)
        || !(-100_000.0..=100_000.0).contains(&speed_x)
        || !(0.0..=1.0).contains(&restitution)
        || !(0.05..=5.0).contains(&duration)
    {
        return Err("剛体球の開始点と設定値を入力範囲内にしてください。".into());
    }
    let height = z - floor_z;
    if height <= radius {
        return Err("球が床に重ならない高さに開始点を置いてください。".into());
    }

    let ball_radius = radius / MILLIMETERS_PER_METER;
    let steps = (duration * STEPS_PER_SECOND).ceil() as usize;
    let integration = IntegrationParameters {
        dt: duration / steps as f64,
        length_unit: ball_radius,
        max_ccd_substeps: 4,
        ..IntegrationParameters::default()
    };
    let mut bodies = RigidBodySet::new();
    let ball = bodies.insert(
        RigidBodyBuilder::dynamic()
            .translation(Vector::new(0.0, 0.0, height / MILLIMETERS_PER_METER))
            .linvel(Vector::new(speed_x / MILLIMETERS_PER_METER, 0.0, 0.0))
            .ccd_enabled(true)
            .build(),
    );
    let mut colliders = ColliderSet::new();
    colliders.insert(
        ColliderBuilder::new(SharedShape::halfspace(Vector::Z))
            .friction(0.0)
            .build(),
    );
    colliders.insert_with_parent(
        ColliderBuilder::new(SharedShape::new(Ball::new(ball_radius)))
            .friction(0.0)
            .restitution(restitution)
            .restitution_combine_rule(CoefficientCombineRule::Max)
            .build(),
        ball,
        &mut bodies,
    );
    let mut pipeline = PhysicsPipeline::new();
    let mut islands = IslandManager::new();
    let mut broad_phase = BroadPhaseBvh::new();
    let mut narrow_phase = NarrowPhase::new();
    let mut impulse_joints = ImpulseJointSet::new();
    let mut multibody_joints = MultibodyJointSet::new();
    let mut ccd = CCDSolver::new();
    let mut soft_bodies = SoftBodySet::new();

    let mut points = Vec::with_capacity(steps + 1);
    points.push(start);
    for _ in 0..steps {
        cancelled(cancel)?;
        pipeline.step(
            Vector::new(0.0, 0.0, -GRAVITY),
            &integration,
            &mut islands,
            &mut broad_phase,
            &mut narrow_phase,
            &mut bodies,
            &mut colliders,
            &mut impulse_joints,
            &mut multibody_joints,
            &mut soft_bodies,
            &mut ccd,
            &(),
            &(),
        );
        let body = bodies
            .get_mut(ball)
            .ok_or("剛体球の計算状態を取得できませんでした。")?;
        let mut position = body.translation();
        if position.z < ball_radius {
            // Time stepping can leave penetration after a contact. Enforce
            // the plane constraint before the next step and before sampling.
            position.z = ball_radius;
            body.set_translation(position, false);

            let mut velocity = body.linvel();
            if velocity.z < 0.0 {
                let impact_speed = -velocity.z;
                velocity.z = if impact_speed > GRAVITY * integration.dt {
                    impact_speed * restitution
                } else {
                    0.0
                };
                body.set_linvel(velocity, velocity.z > 0.0);
            }
        }
        let point = [
            x + position.x * MILLIMETERS_PER_METER,
            y + position.y * MILLIMETERS_PER_METER,
            floor_z + (position.z * MILLIMETERS_PER_METER).max(radius),
        ];
        if points.last() != Some(&point) {
            points.push(point);
        }
    }
    cancelled(cancel)?;
    Ok(points)
}
