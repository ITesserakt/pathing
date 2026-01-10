use crate::domain::{EndPoint, Obstacle, StartPoint};
use crate::utils::point_segment_distance_2d;
use bevy::camera::primitives::Aabb;
use bevy::math::bounding::{Aabb2d, BoundingVolume, RayCast2d};
use bevy::prelude::*;
use bevy::window::RequestRedraw;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;
use ordered_float::OrderedFloat;
use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
struct Goal {
    destination: Vec2,
    origin: Vec2,
}

#[derive(Debug, Component, Deref, DerefMut)]
struct Center(Vec2);

#[derive(Debug, Resource)]
struct VectorState {
    goals: VecDeque<Goal>,
    path: Vec<(Vec2, Vec2)>,
    time_elapsed: Duration,
    unsolvable: bool,
}

#[derive(Debug, Resource, Clone)]
pub struct VectorSolverConfig {
    pub goals_per_frame: usize,
    pub obstacle_offset: f32,
    pub trial_vector_dissipation: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Solution {
    #[default]
    Pending,
    Ready,
    Unsolvable,
}

#[derive(Debug, Resource, Default)]
pub struct VectorSolverProperties {
    pub solved: Solution,
    pub path_length: f32,
    pub time_to_solve: Duration,
}

#[derive(Debug, Resource, Default, PartialEq, Eq, Clone, Copy)]
pub struct RunState(bool);

pub struct VectorSolverPlugin;
pub struct VectorSolverViewPlugin;

#[derive(Debug, Default, Reflect, GizmoConfigGroup)]
struct OptimizedPathGizmoGroup;

impl RunState {
    pub const RUNNING: Self = Self(true);
    pub const IDLE: Self = Self(false);
}

impl Default for VectorSolverConfig {
    fn default() -> Self {
        Self {
            goals_per_frame: 1,
            obstacle_offset: 0.1,
            trial_vector_dissipation: 0.0,
        }
    }
}

impl Plugin for VectorSolverPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RunState>()
            .init_resource::<VectorSolverConfig>()
            .init_resource::<VectorSolverProperties>()
            .add_systems(PreStartup, combine_obstacles)
            .add_systems(
                Update,
                reset_solver.before(solve).run_if(
                    any_match_filter::<(Changed<Transform>, With<Obstacle>)>
                        .or(resource_changed::<StartPoint>)
                        .or(resource_changed::<EndPoint>)
                        .or(resource_changed::<VectorSolverConfig>),
                ),
            )
            .add_systems(
                Update,
                solve.run_if(
                    resource_exists_and_equals(RunState::RUNNING)
                        .and(resource_exists_and_changed::<VectorState>),
                ),
            )
            .add_systems(
                Update,
                sync_properties.run_if(resource_exists_and_changed::<VectorState>),
            );
    }
}

impl Plugin for VectorSolverViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_gizmo_group::<OptimizedPathGizmoGroup>()
            .add_systems(Startup, config_gizmos)
            .add_systems(Update, draw_state);
    }
}

impl Goal {
    fn new(origin: Vec2, destination: Vec2) -> Self {
        Self {
            origin,
            destination,
        }
    }
}

impl VectorState {
    fn reset(&mut self, start_goal: Goal) {
        self.goals.clear();
        self.goals.push_back(start_goal);
        self.path.clear();
        self.time_elapsed = Duration::ZERO;
        self.unsolvable = false;
    }

    fn new(start_goal: Goal) -> Self {
        Self {
            path: vec![],
            goals: VecDeque::from([start_goal]),
            time_elapsed: Duration::ZERO,
            unsolvable: false,
        }
    }
}

fn config_gizmos(mut store: ResMut<GizmoConfigStore>) {
    let (config, _) = store.config_mut::<OptimizedPathGizmoGroup>();
    config.line.style = GizmoLineStyle::Dashed {
        gap_scale: 5.0,
        line_scale: 5.0,
    };
    config.line.joints = GizmoLineJoint::Bevel;
}

fn draw_state(
    state: If<Res<VectorState>>,
    obstacles: Query<&Center>,
    mut gizmos: Gizmos,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    if state.is_changed() {
        redraw.write(RequestRedraw);
    }

    for &(from, to) in &state.path {
        gizmos.line_2d(from, to, Srgba::RED);
    }

    for goal in &state.goals {
        gizmos.line_2d(goal.origin, goal.destination, Srgba::GREEN);
    }

    for center in obstacles {
        gizmos.circle_2d(
            **center,
            0.5,
            Srgba::RED.mix(&Srgba::BLUE, 0.5).lighter(0.3),
        );
    }
}

fn reset_solver(
    mut state: Option<ResMut<VectorState>>,
    mut properties: ResMut<VectorSolverProperties>,
    start: Res<StartPoint>,
    end: Res<EndPoint>,
    obstacles: Query<(Entity, Option<&mut Center>, &Transform), With<Obstacle>>,
    mut commands: Commands,
) {
    let main_goal = Goal::new(**start, **end);
    if let Some(state) = state.as_mut() {
        state.reset(main_goal);
    } else {
        commands.insert_resource(VectorState::new(main_goal));
    }

    for (id, center, transform) in obstacles {
        match center {
            None => {
                commands
                    .entity(id)
                    .insert(Center(transform.translation.xy()));
            }
            Some(mut center) => **center = transform.translation.xy(),
        }
    }

    properties.time_to_solve = Duration::ZERO;
}

fn sync_properties(state: Res<VectorState>, mut properties: ResMut<VectorSolverProperties>) {
    properties.solved = match (state.goals.len(), state.unsolvable) {
        (_, true) => Solution::Unsolvable,
        (0, false) => Solution::Ready,
        (_, false) => Solution::Pending,
    };
    properties.path_length = state.path.iter().map(|(from, to)| from.distance(*to)).sum();
    properties.time_to_solve += state.time_elapsed;
}

fn combine_vec((acc, count): (Vec2, u32), next: Vec2) -> (Vec2, u32) {
    (acc + next, count + 1)
}

fn solve_single_goal(
    origin: Vec2,
    destination: Vec2,
    obstacles: &mut Query<(&Transform, &Obstacle, &Aabb, &mut Center)>,
    obstacle_offset: f32,
    dissipation: f32,
) -> Option<Receiver<Option<Vec2>>> {
    let direction = Dir2::new(destination - origin).ok()?;
    let cast = RayCast2d::new(origin, direction, origin.distance(destination));

    let (tx, rx) = std::sync::mpsc::channel();
    obstacles.par_iter_mut().for_each_init(
        move || tx.clone(),
        move |tx, (transform, obstacle, aabb, mut center)| {
            let isometry = Isometry2d::new(
                transform.translation.xy(),
                transform.rotation.to_euler(EulerRot::ZYZ).0.into(),
            );
            if obstacle.contains(origin, isometry) || obstacle.contains(destination, isometry) {
                _ = tx.send(None);
                return;
            }
            let aabb = Aabb2d::new(aabb.center.xy(), aabb.half_extents.xy())
                .transformed_by(isometry.translation, isometry.rotation);
            if cast.aabb_intersection_at(&aabb).is_none() {
                return;
            }

            let (sum, cnt) = obstacle
                .ray_intersection(isometry, &cast)
                .map(|it| it.point)
                .fold((Vec2::ZERO, 0), combine_vec);
            if cnt == 0 {
                return;
            }

            let median = sum / cnt as f32;
            let (center, direction) = match Dir2::new(median - **center) {
                Ok(direction) => {
                    let next_center = median.lerp(**center, dissipation);
                    (std::mem::replace(&mut **center, next_center), direction)
                }
                _ => {
                    **center = transform.translation.xy();
                    (**center, Dir2::new(median - **center).unwrap())
                }
            };
            let cast = RayCast2d::new(center, direction, f32::INFINITY);
            let local_intersection = obstacle.ray_intersection(isometry, &cast).min_by_key(|it| {
                let original_cast_segment = Segment2d::new(origin, destination);
                let distance = point_segment_distance_2d(it.point, original_cast_segment);
                OrderedFloat(distance)
            });

            if let Some(hit) = local_intersection {
                let outside = hit.segment.scaled_direction().perp_dot(direction.as_vec2());
                _ = tx.send(Some(
                    hit.point + obstacle_offset * outside.signum() * direction,
                ))
            }
        },
    );

    Some(rx)
}

fn solve(
    mut state: ResMut<VectorState>,
    mut obstacles: Query<(&Transform, &Obstacle, &Aabb, &mut Center)>,
    config: Res<VectorSolverConfig>,
) {
    if state.goals.is_empty() || state.unsolvable {
        return;
    }
    let now = Instant::now();
    let to_take = state.goals.len().min(config.goals_per_frame);
    let range = state.goals.len() - to_take..;
    let to_process = state.goals.drain(range).collect::<Vec<_>>();
    'goals: for goal in to_process.into_iter().rev() {
        let Some(rx) = solve_single_goal(
            goal.origin,
            goal.destination,
            &mut obstacles,
            config.obstacle_offset,
            config.trial_vector_dissipation,
        ) else {
            continue;
        };

        let mut any_broken = false;
        let intersection = 'receives: loop {
            match rx.recv() {
                Ok(Some(x)) => break 'receives x,
                // Point end up inside some obstacle or resulting line will intersect obstacle
                Ok(None) => {
                    any_broken = true;
                    continue 'receives;
                }
                Err(_) if any_broken => {
                    state.unsolvable = true;
                    return;
                }
                Err(_) => {
                    state.path.push((goal.origin, goal.destination));
                    continue 'goals;
                }
            }
        };
        state.goals.push_back(Goal::new(goal.origin, intersection));
        state
            .goals
            .push_back(Goal::new(intersection, goal.destination));
    }
    state.time_elapsed = now.elapsed();
}

fn combine_obstacles(world: &mut World) {
    let mut query = world.query::<(Entity, &Obstacle)>();
    let mut to_remove = HashSet::new();
    let mut to_spawn = vec![];
    info!(
        "Checking obstacle overlapping across {} entries",
        query.iter(world).len()
    );
    loop {
        let mut iter = query.iter_combinations(world);

        while let Some([(id1, obstacle1), (id2, obstacle2)]) = iter.fetch_next() {
            if to_remove.contains(&id1) || to_remove.contains(&id2) {
                continue;
            }
            if obstacle1
                .overlay(obstacle2, OverlayRule::Intersect, FillRule::EvenOdd)
                .is_empty()
            {
                continue;
            }
            let mut unions = obstacle1.overlay(obstacle2, OverlayRule::Union, FillRule::EvenOdd);
            if unions.len() != 1 {
                warn!("Obstacle combination resulted in multiple shapes");
            }
            let mut union = unions.pop().unwrap();
            if union.len() != 1 {
                warn!("Obstacle combination resulted in multiple contours");
            }
            let contour = union.pop().unwrap();
            let Ok((obstacle, _)) = Obstacle::new(contour.into_iter().map(|it| vec2(it[0], it[1])))
            else {
                error!("Cannot combine overlapping obstacles");
                continue;
            };

            to_remove.insert(id1);
            to_remove.insert(id2);
            to_spawn.push(obstacle);
        }

        if to_remove.is_empty() && to_spawn.is_empty() {
            break;
        }

        for id in to_remove.drain() {
            _ = world.try_despawn(id);
        }

        let spawned_amount = world.spawn_batch(to_spawn.drain(..)).len();

        info!(
            "Obstacle combination produced {} new obstacles, {} in total",
            spawned_amount,
            query.iter(world).len()
        );
    }
}
