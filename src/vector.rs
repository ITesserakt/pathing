use crate::domain::Obstacle;
use crate::utils::point_segment_distance_2d;
use bevy::camera::primitives::Aabb;
use bevy::ecs::batching::BatchingStrategy;
use bevy::ecs::entity::EntityHashMap;
use bevy::math::FloatOrd;
use bevy::math::bounding::{Aabb2d, BoundingVolume, RayCast2d};
use bevy::prelude::*;
use bevy::window::RequestRedraw;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;
use smallvec::SmallVec;
use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
struct Goal {
    destination: Vec2,
    origin: Vec2,
}

#[derive(Debug, Component, Deref, DerefMut)]
struct Center(Vec2);

#[derive(Debug, Component)]
#[require(Properties)]
struct Model {
    goals: VecDeque<Goal>,
    path: Vec<(Vec2, Vec2)>,
    centers: EntityHashMap<Center>,
}

#[derive(Debug, Component, Default)]
#[require(Solution)]
pub struct Properties {
    pub total_length: f32,
    pub total_duration: Duration,
}

#[derive(Debug, Component)]
pub struct Config {
    pub goals_per_iteration: usize,
    pub obstacle_offset: f32,
    pub trial_vector_dissipation: f32,
    pub start_point: Vec2,
    pub end_point: Vec2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Component)]
#[component(immutable)]
pub enum Solution {
    Pending,
    #[default]
    Disabled,
    Ready,
    Unsolvable,
}

pub struct VectorSolverPlugin;
pub struct VectorSolverViewPlugin;

#[derive(Debug, Resource, Default)]
pub struct DrawModel;

#[derive(Debug, Default, Reflect, GizmoConfigGroup)]
struct OptimizedPathGizmoGroup;

impl Plugin for VectorSolverPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreStartup, combine_obstacles)
            .add_systems(
                Update,
                reset_solvers.run_if(
                    any_match_filter::<(Changed<Transform>, With<Obstacle>)>
                        .or(any_match_filter::<Changed<Config>>),
                ),
            )
            .add_systems(Update, spawn_solvers.after_ignore_deferred(reset_solvers))
            .add_systems(Update, solve_many);
    }
}

impl Plugin for VectorSolverViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_gizmo_group::<OptimizedPathGizmoGroup>()
            .init_resource::<DrawModel>()
            .add_systems(Startup, config_gizmos)
            .add_systems(Update, draw_state.run_if(resource_exists::<DrawModel>));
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

fn config_gizmos(mut store: ResMut<GizmoConfigStore>) {
    let (config, _) = store.config_mut::<OptimizedPathGizmoGroup>();
    config.line.style = GizmoLineStyle::Dashed {
        gap_scale: 5.0,
        line_scale: 5.0,
    };
    config.line.joints = GizmoLineJoint::Bevel;
}

fn draw_state(
    models: Query<Ref<Model>>,
    mut gizmos: Gizmos,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    if models.iter().any(|it| it.is_changed()) {
        redraw.write(RequestRedraw);
    }

    for model in models {
        for &(from, to) in &model.path {
            gizmos.line_2d(from, to, Srgba::RED);
        }

        for goal in &model.goals {
            gizmos.line_2d(goal.origin, goal.destination, Srgba::GREEN);
            gizmos.cross_2d(goal.origin, 0.5, Srgba::GREEN.with_blue(0.5));
        }

        for (_, center) in &model.centers {
            gizmos.circle_2d(
                **center,
                0.5,
                Srgba::RED.mix(&Srgba::BLUE, 0.5).lighter(0.3),
            );
        }
    }
}

fn spawn_solvers(configs: Populated<(Entity, &Config), Added<Config>>, mut commands: Commands) {
    for (id, config) in configs {
        let main_goal = Goal::new(config.start_point, config.end_point);

        commands.entity(id).insert(Model {
            goals: VecDeque::from([main_goal]),
            path: vec![],
            centers: EntityHashMap::new(),
        });
    }
}

fn reset_solvers(
    models: Query<(Entity, &mut Model, &mut Properties, Ref<Config>)>,
    obstacles: Query<(), (Changed<Transform>, With<Obstacle>)>,
    mut commands: Commands,
) {
    let any_obstacle_changed = !obstacles.is_empty();

    for (id, mut model, mut properties, config) in models {
        if !any_obstacle_changed && !config.is_changed() {
            continue;
        }

        let main_goal = Goal::new(config.start_point, config.end_point);

        model.goals.clear();
        model.goals.push_back(main_goal);
        model.path.clear();
        model.centers.clear();

        properties.total_length = 0.0;
        properties.total_duration = Duration::ZERO;

        commands.entity(id).insert(Solution::Disabled);
    }
}

fn combine_vec((acc, count): (Vec2, u32), next: Vec2) -> (Vec2, u32) {
    (acc + next, count + 1)
}

enum GoalResolution {
    Failure,
    DegradedGoal,
    Success {
        intermediate_goal: Vec2,
        next_center: Vec2,
        obstacle_id: Entity,
    },
}

fn solve_single_goal(
    Goal {
        origin,
        destination,
    }: Goal,
    obstacles: &Query<(Entity, &Transform, &Obstacle, &Aabb)>,
    obstacle_offset: f32,
    dissipation: f32,
    centers: &EntityHashMap<Center>,
) -> impl IntoIterator<Item = GoalResolution> + use<> {
    let mut result = SmallVec::<[_; 1]>::new();
    let direction = match Dir2::new(destination - origin) {
        Ok(x) => x,
        Err(_) => {
            result.push(GoalResolution::DegradedGoal);
            return result;
        }
    };
    let cast = RayCast2d::new(origin, direction, origin.distance(destination));

    obstacles
        .iter()
        .for_each(|(id, transform, obstacle, aabb)| {
            let isometry = Isometry2d::new(
                transform.translation.xy(),
                transform.rotation.to_euler(EulerRot::ZYZ).0.into(),
            );
            if obstacle.contains(origin, isometry) || obstacle.contains(destination, isometry) {
                result.push(GoalResolution::Failure);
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
            let center = centers
                .get(&id)
                .map_or(transform.translation.xy(), |it| it.0);
            let (center, next_center, direction) = match Dir2::new(median - center) {
                Ok(direction) => {
                    let next_center = median.lerp(center, dissipation);
                    (center, next_center, direction)
                }
                _ => {
                    let center = transform.translation.xy();
                    (center, center, Dir2::new(median - center).unwrap())
                }
            };
            let cast = RayCast2d::new(center, direction, f32::INFINITY);
            let local_intersection = obstacle.ray_intersection(isometry, &cast).min_by_key(|it| {
                let original_cast_segment = Segment2d::new(origin, destination);
                let distance = point_segment_distance_2d(it.point, original_cast_segment);
                FloatOrd(distance)
            });

            if let Some(hit) = local_intersection {
                let outside = hit.segment.scaled_direction().perp_dot(direction.as_vec2());
                result.push(GoalResolution::Success {
                    intermediate_goal: hit.point + obstacle_offset * outside.signum() * direction,
                    next_center,
                    obstacle_id: id,
                })
            }
        });

    result
}

fn solve_many(
    mut models: Query<(Entity, &mut Model, &mut Properties, &Config, &Solution)>,
    obstacles: Query<(Entity, &Transform, &Obstacle, &Aabb)>,
    mut commands: Commands,
) {
    #[repr(packed)]
    struct PropagateSolution {
        on: u64,
        value: Solution,
    }
    const { assert!(size_of::<PropagateSolution>() == 9) };

    let (tx, rx) = std::sync::mpsc::channel();
    models
        .par_iter_mut()
        .batching_strategy(BatchingStrategy::new().batches_per_thread(50))
        .for_each_init(
            || tx.clone(),
            |tx, (id, mut model, mut properties, config, solution)| {
                match solution {
                    Solution::Unsolvable => return,
                    Solution::Ready => return,
                    Solution::Pending if model.goals.is_empty() => {
                        _ = tx.send(PropagateSolution {
                            on: id.to_bits(),
                            value: Solution::Ready,
                        });
                        return;
                    }
                    Solution::Pending => {}
                    Solution::Disabled => return,
                }

                let now = Instant::now();
                let to_take = model.goals.len().min(config.goals_per_iteration);
                let range = model.goals.len() - to_take..;
                let to_process = model.goals.drain(range).collect::<SmallVec<[_; 2]>>();

                'goals: for goal in to_process.into_iter().rev() {
                    let container = solve_single_goal(
                        goal,
                        &obstacles,
                        config.obstacle_offset,
                        config.trial_vector_dissipation,
                        &model.centers,
                    );
                    let mut rx = container.into_iter();

                    let mut any_broken = false;
                    let intersection = 'receives: loop {
                        match rx.next() {
                            Some(GoalResolution::Failure) => {
                                // point end up inside some obstacle or resulting line will intersect obstacle
                                any_broken = true;
                                continue 'receives;
                            }
                            Some(GoalResolution::DegradedGoal) => {
                                // origin and destination actually are the same points now
                                // we can safely skip them
                                continue 'goals;
                            }
                            Some(GoalResolution::Success {
                                intermediate_goal,
                                next_center,
                                obstacle_id,
                            }) => {
                                // split old goal into two and update obstacle's center
                                model.centers.insert(obstacle_id, Center(next_center));
                                break 'receives intermediate_goal;
                            }
                            None if any_broken => {
                                _ = tx.send(PropagateSolution {
                                    on: id.to_bits(),
                                    value: Solution::Unsolvable,
                                });
                                return;
                            }
                            None => {
                                let length = goal.origin.distance(goal.destination);
                                model.path.push((goal.origin, goal.destination));
                                properties.total_length += length;
                                continue 'goals;
                            }
                        }
                    };

                    model.goals.push_back(Goal {
                        origin: goal.origin,
                        destination: intersection,
                    });
                    model.goals.push_back(Goal {
                        origin: intersection,
                        destination: goal.destination,
                    });
                }
                properties.total_duration += now.elapsed();
            },
        );
    drop(tx);

    for propagation in rx {
        commands
            .entity(Entity::from_bits(propagation.on))
            .insert(propagation.value);
    }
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
