use std::{
    io::{ErrorKind, Write},
    time::Duration,
};

use bevy::{
    camera::primitives::Aabb,
    math::bounding::{Aabb2d, BoundingVolume},
    prelude::*,
};
use colorschemes::ColorScheme;
use image::{ImageBuffer, Rgba, RgbaImage, codecs::png::PngEncoder};
use pathing::{
    domain::{EndPoint, Obstacle, SearchArea, StartPoint},
    vector,
};
use serde::Serialize;

use crate::config::{HyperHeadlessArgs, ImageHeadlessArgs, MovablePoint};

pub struct HyperHeadlessPlugin(pub HyperHeadlessArgs);

#[derive(Debug, Event)]
enum DumpEvent {
    OnTimeout { solver_id: Entity },
    OnResult { solver_id: Entity },
}

#[derive(Debug, Resource)]
struct Timeout(Duration);
#[derive(Debug, Component, Deref)]
#[component(immutable)]
struct Position(UVec2);

struct Output(Box<dyn Write>);

#[derive(Debug, Resource)]
struct OutputTexture {
    data: Vec<f32>,
    maximum: f32,
    minimum: f32,
    size: UVec2,
}

#[derive(Debug, Resource, Deref)]
struct OutputColorscheme(ColorScheme<Srgba>);

pub struct ImageHeadlessPlugin(pub ImageHeadlessArgs);

impl Plugin for ImageHeadlessPlugin {
    fn build(&self, app: &mut App) {
        if self.0.output.is_file() {
            match std::fs::remove_file(self.0.output.filename()) {
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => panic!("Unable to clear output: {e}"),
            };
        }
        let output = self.0.output.clone().into_writer().unwrap();
        let goals_per_iteration = self.0.goals_per_frame;
        let obstacle_offset = self.0.obstacle_offset;
        let trial_vector_dissipation = self.0.trial_vector_dissipation;
        let point_to_move = self.0.point_to_move;
        let size = uvec2(self.0.width, self.0.height);

        app.insert_non_send_resource(Output(Box::new(output)))
            .insert_resource(Timeout(self.0.timeout))
            .insert_resource(OutputColorscheme(ColorScheme::spectral_discrete()))
            .add_systems(Startup, init_search_area)
            .add_systems(PostStartup, move |world: &mut World| {
                let start = **world.resource::<StartPoint>();
                let end = **world.resource::<EndPoint>();
                let iter = world.resource_scope(|_, area: Mut<SearchArea>| {
                    let interval_x = Interval::new(area.min.x, area.max.x).unwrap();
                    let interval_y = Interval::new(area.min.y, area.max.y).unwrap();

                    interval_x
                        .spaced_points(size.x as usize)
                        .unwrap()
                        .enumerate()
                        .flat_map(move |(i, x)| {
                            interval_y
                                .spaced_points(size.y as usize)
                                .unwrap()
                                .enumerate()
                                .map(move |(j, y)| (vec2(x, y), uvec2(i as u32, j as u32)))
                        })
                });

                world.spawn_batch(iter.map(|(wpos, ipos)| {
                    (
                        vector::Config {
                            goals_per_iteration,
                            obstacle_offset,
                            trial_vector_dissipation,
                            start_point: match point_to_move {
                                MovablePoint::Start => wpos,
                                MovablePoint::End => start,
                            },
                            end_point: match point_to_move {
                                MovablePoint::Start => end,
                                MovablePoint::End => wpos,
                            },
                        },
                        Position(ipos),
                        vector::Solution::Pending,
                    )
                }));

                world.insert_resource(OutputTexture {
                    size: size,
                    data: vec![0.0; size.x as usize * size.y as usize],
                    maximum: f32::NEG_INFINITY,
                    minimum: f32::INFINITY,
                });
            })
            .add_systems(Last, (solvers_timeout, stop_when_all_completed))
            .add_observer(send_dump_on_result)
            .add_observer(save_result_on_dump_in_image);
    }
}

impl Plugin for HyperHeadlessPlugin {
    fn build(&self, app: &mut App) {
        if self.0.output.is_file() {
            match std::fs::remove_file(self.0.output.filename()) {
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => panic!("Unable to clear output: {e}"),
            };
        }
        let output = self.0.output.clone().into_writer().unwrap();

        app.insert_non_send_resource(Output(Box::new(output)))
            .insert_resource(Timeout(self.0.timeout))
            .add_systems(PostStartup, move |world: &mut World| {
                let iter = ConfigIter::default();
                let start = **world.resource::<StartPoint>();
                let end = **world.resource::<EndPoint>();

                world.spawn_batch(iter.map(|(gpi, of, tvd)| {
                    (
                        vector::Config {
                            goals_per_iteration: gpi,
                            obstacle_offset: of,
                            trial_vector_dissipation: tvd,
                            start_point: start,
                            end_point: end,
                        },
                        vector::Solution::Pending,
                    )
                }));
            })
            .add_systems(Last, (solvers_timeout, stop_when_all_completed))
            .add_observer(send_dump_on_result)
            .add_observer(save_result_on_dump_in_file);
    }
}

impl OutputTexture {
    #[inline]
    fn add_point(&mut self, at: UVec2, weight: f32) {
        self.maximum = self.maximum.max(weight);
        self.minimum = self.minimum.min(weight);
        self.data[at.y as usize * self.size.x as usize + at.x as usize] = weight;
    }

    #[inline]
    fn render_to_scaled<T: Into<Srgba> + Mix + Clone + Send + Sync>(
        &self,
        color_scheme: &ColorScheme<T>,
        scale: impl Fn(f32) -> f32 + Send + Sync,
    ) -> RgbaImage {
        let domain = color_scheme.domain();
        ImageBuffer::from_par_fn(self.size.x, self.size.y, |i, j| {
            let weight = scale(self.at(i, self.size.y - j - 1));
            let weight_mapped = (weight - scale(self.minimum)) * domain.length()
                / (scale(self.maximum) - scale(self.minimum))
                + domain.start();
            let color = color_scheme.sample_unchecked(weight_mapped);
            Rgba(color.into().to_u8_array())
        })
    }

    #[inline]
    fn at(&self, x: u32, y: u32) -> f32 {
        self.data[y as usize * self.size.x as usize + x as usize]
    }
}

fn send_dump_on_result(
    solution: On<Insert, vector::Solution>,
    solvers: Query<&vector::Solution>,
    mut commands: Commands,
) {
    let Ok(vector::Solution::Ready | vector::Solution::Unsolvable) = solvers.get(solution.entity)
    else {
        return;
    };
    commands.trigger(DumpEvent::OnResult {
        solver_id: solution.entity,
    });
}

fn solvers_timeout(
    solvers: Query<(Entity, &vector::Properties)>,
    timeout: Res<Timeout>,
    mut commands: Commands,
) {
    for (id, props) in solvers {
        if props.total_duration > timeout.0 {
            commands.entity(id).insert(vector::Solution::Disabled);
            commands.trigger(DumpEvent::OnTimeout { solver_id: id });
        }
    }
}

fn stop_when_all_completed(
    solvers: Query<&vector::Solution>,
    mut app_exit_writer: MessageWriter<AppExit>,
    mut output: NonSendMut<Output>,
    output_image: Option<Res<OutputTexture>>,
    color_scheme: Option<Res<OutputColorscheme>>,
) -> bevy::ecs::error::Result {
    if !solvers.is_empty()
        && !solvers
            .iter()
            .all(|it| !matches!(it, vector::Solution::Pending))
    {
        return Ok(());
    }

    if let Some(image) = output_image
        && let Some(color_scheme) = color_scheme
    {
        let image = image.render_to_scaled(&*color_scheme, f32::cbrt);
        image.write_with_encoder(PngEncoder::new(&mut output.0))?;
    }

    app_exit_writer.write(AppExit::Success);
    Ok(())
}

fn init_search_area(
    obstacles: Query<(&Transform, &Aabb), With<Obstacle>>,
    start: Res<StartPoint>,
    end: Res<EndPoint>,
    mut commands: Commands,
) {
    let outer_aabb = Aabb2d {
        min: start.min(**end),
        max: start.max(**end),
    };
    let search_area = obstacles
        .into_iter()
        .fold(outer_aabb, |acc, (transform, aabb)| {
            let isometry = Isometry2d::new(
                transform.translation.xy(),
                transform.rotation.to_euler(EulerRot::ZYZ).0.into(),
            );
            let aabb2d = Aabb2d::new(aabb.center.xy(), aabb.half_extents.xy())
                .transformed_by(isometry.translation, isometry.rotation);
            acc.merge(&aabb2d)
        });
    commands.insert_resource(SearchArea(search_area));
}

#[derive(Debug, Resource)]
struct ConfigIter {
    goals_per_frame_range: Vec<usize>,
    obstacle_offsets: Vec<f32>,
    trial_vector_dissipations: Vec<f32>,
    progression: (usize, usize, usize),
}

impl Default for ConfigIter {
    fn default() -> Self {
        Self {
            goals_per_frame_range: vec![1, 2, 3],
            obstacle_offsets: (0..)
                .take(500)
                .map(|it| it as f32 * (2.0_f32.log10() + 3.0) / 500.0 - 3.0)
                .map(|it| 10.0_f32.powf(it))
                .collect(),
            trial_vector_dissipations: (0..).take(10).map(|it| it as f32 / 10.0).collect(),
            progression: (0, 0, 0),
        }
    }
}

impl Iterator for ConfigIter {
    type Item = (usize, f32, f32);

    fn next(&mut self) -> Option<Self::Item> {
        let tvd = match self
            .trial_vector_dissipations
            .get(self.progression.0)
            .copied()
        {
            Some(gpf) => gpf,
            None => {
                self.progression.0 = 0;
                self.progression.1 += 1;
                self.trial_vector_dissipations[0]
            }
        };

        let of = match self.obstacle_offsets.get(self.progression.1).copied() {
            Some(of) => of,
            None => {
                self.progression.1 = 0;
                self.progression.2 += 1;
                self.obstacle_offsets[0]
            }
        };

        let gpf = match self.goals_per_frame_range.get(self.progression.2).copied() {
            Some(tvd) => tvd,
            None => return None,
        };

        self.progression.0 += 1;
        Some((gpf, of, tvd))
    }
}

fn save_result_on_dump_in_image(
    dump: On<DumpEvent>,
    mut output_image: ResMut<OutputTexture>,
    solvers: Query<(Entity, &vector::Properties, &vector::Solution, &Position)>,
    mut commands: Commands,
) -> bevy::ecs::error::Result {
    let solver = match &*dump {
        DumpEvent::OnTimeout { solver_id } => solvers.get(*solver_id),
        DumpEvent::OnResult { solver_id } => solvers.get(*solver_id),
    };
    let Ok((id, props, solution, pos)) = solver else {
        return Ok(());
    };

    let pixel_color = match solution {
        vector::Solution::Pending => unreachable!(),
        vector::Solution::Unsolvable => 0.0,
        vector::Solution::Ready => props.total_length,
        vector::Solution::Disabled => 0.0,
    };
    output_image.add_point(**pos, pixel_color);
    commands.entity(id).despawn();

    Ok(())
}

fn save_result_on_dump_in_file(
    dump: On<DumpEvent>,
    solvers: Query<(
        Entity,
        &vector::Properties,
        &vector::Config,
        &vector::Solution,
    )>,
    mut output: NonSendMut<Output>,
    mut commands: Commands,
) -> bevy::ecs::error::Result {
    #[derive(Debug, Serialize)]
    struct Entry {
        trial_vector_dissipation: f32,
        obstacle_offset: f32,
        goals_per_iteration: usize,
        elapsed: Option<u128>,
        length: Option<f32>,
        goals: usize,
    }

    let solver = match &*dump {
        DumpEvent::OnTimeout { solver_id } => solvers.get(*solver_id),
        DumpEvent::OnResult { solver_id } => solvers.get(*solver_id),
    };
    let Ok((id, props, config, solution)) = solver else {
        return Ok(());
    };

    let (elapsed, length, goals) = match solution {
        vector::Solution::Pending => unreachable!(),
        vector::Solution::Unsolvable => (
            Some(props.total_duration.as_nanos()),
            None,
            props.total_goals,
        ),
        vector::Solution::Ready => (
            Some(props.total_duration.as_nanos()),
            Some(props.total_length),
            props.total_goals,
        ),
        vector::Solution::Disabled => (None, None, props.total_goals),
    };

    serde_json::to_writer(
        &mut output.0,
        &Entry {
            goals_per_iteration: config.goals_per_iteration,
            obstacle_offset: config.obstacle_offset,
            trial_vector_dissipation: config.trial_vector_dissipation,
            elapsed,
            length,
            goals,
        },
    )?;
    writeln!(&mut output.0)?;
    commands.entity(id).despawn();

    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::headless::ConfigIter;

    #[test]
    fn test_config_iteration() {
        let iter = ConfigIter {
            goals_per_frame_range: vec![1, 2],
            obstacle_offsets: vec![1.0, 2.0],
            trial_vector_dissipations: vec![1.0, 2.0],
            progression: (0, 0, 0),
        };

        assert_eq!(iter.count(), 8);
    }
}
