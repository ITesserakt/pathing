use std::{
    io::{Write, stdout},
    ops::DerefMut,
};

use bevy::{
    camera::primitives::Aabb,
    math::bounding::{Aabb2d, BoundingVolume},
    prelude::*,
};
use image::{ImageBuffer, Rgba, codecs::png::PngEncoder};
use pathing::{
    domain::{EndPoint, Obstacle, SearchArea, StartPoint},
    vector::{RunState, VectorSolverConfig, VectorSolverProperties},
};
use serde::Serialize;

use crate::config::{HyperHeadlessArgs, ImageHeadlessArgs, MovablePoint};

pub struct HyperHeadlessPlugin(pub HyperHeadlessArgs);

#[derive(Debug, Resource)]
struct Timeout(Timer);

impl std::ops::DerefMut for Timeout {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl std::ops::Deref for Timeout {
    type Target = Timer;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Debug, Event)]
enum DumpEvent {
    OnTimeout,
    OnResult { solved: bool, length: f32 },
}

#[derive(Debug)]
enum Solution {
    OutOfTime,
    Unsolvable,
    Ready { length: f32 },
}

struct Output(Box<dyn Write>);
struct OutputTexture {
    heatmap: libheatmap::heatmap::Heatmap,
    width: u32,
    height: u32,
}

pub struct ImageHeadlessPlugin(pub ImageHeadlessArgs);

impl Plugin for ImageHeadlessPlugin {
    fn build(&self, app: &mut App) {
        let output = self.0.output.clone().into_writer().unwrap();
        let initial_config = VectorSolverConfig {
            goals_per_frame: self.0.goals_per_frame,
            obstacle_offset: self.0.obstacle_offset,
            trial_vector_dissipation: self.0.trial_vector_dissipation,
        };
        let density = self.0.density;

        app.insert_non_send_resource(Output(Box::new(output)))
            .insert_resource(Timeout(Timer::new(self.0.timeout, TimerMode::Once)))
            .add_systems(Startup, enable_solver)
            .add_systems(Startup, init_search_area)
            .add_systems(PostStartup, move |world: &mut World| {
                world.insert_resource(initial_config.clone());
                world.resource_scope(|w, area: Mut<SearchArea>| {
                    let iter = PointIter::new(Rect::from_corners(area.min, area.max), density);
                    let width = iter.k;
                    w.insert_non_send_resource(OutputTexture {
                        heatmap: libheatmap::heatmap::Heatmap::new(width, iter.n / width),
                        width,
                        height: iter.n / width,
                    });
                    w.insert_resource(iter);
                });
            })
            .add_systems(Last, tick_timeout)
            .add_systems(Last, send_dump_on_timeout)
            .add_systems(Last, send_dump_on_result);

        match self.0.point_to_move {
            MovablePoint::Start => app.add_observer(save_result_on_dump_in_image::<StartPoint>),
            MovablePoint::End => app.add_observer(save_result_on_dump_in_image::<EndPoint>),
        };
    }
}

impl Plugin for HyperHeadlessPlugin {
    fn build(&self, app: &mut App) {
        let output = self.0.output.clone().into_writer().unwrap();

        app.init_resource::<ConfigIter>()
            .insert_resource(Timeout(Timer::new(self.0.timeout, TimerMode::Once)))
            .insert_non_send_resource(Output(Box::new(output)))
            .add_systems(Startup, enable_solver)
            .add_systems(Startup, populate_initial_config)
            .add_systems(Last, tick_timeout)
            .add_systems(Last, send_dump_on_timeout)
            .add_systems(Last, send_dump_on_result)
            .add_observer(save_result_on_dump_in_file);
    }
}

fn enable_solver(mut state: ResMut<'_, RunState>) {
    *state = RunState::RUNNING;
}

fn populate_initial_config(mut iter: ResMut<ConfigIter>, mut config: ResMut<VectorSolverConfig>) {
    if let Some(next) = iter.next() {
        *config = next;
    }
}

fn tick_timeout(time: Res<Time>, mut timeout: ResMut<Timeout>) {
    timeout.tick(time.delta());
}

fn send_dump_on_timeout(timeout: Res<Timeout>, mut commands: Commands) {
    if timeout.just_finished() {
        commands.trigger(DumpEvent::OnTimeout);
    }
}

fn send_dump_on_result(props: Res<VectorSolverProperties>, mut commands: Commands) {
    if matches!(
        props.solved,
        pathing::vector::Solution::Ready | pathing::vector::Solution::Unsolvable
    ) {
        commands.trigger(DumpEvent::OnResult {
            solved: props.solved == pathing::vector::Solution::Ready,
            length: props.path_length,
        });
    }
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

#[derive(Debug, Resource)]
struct PointIter {
    min: Vec2,
    dv: Vec2,
    k: u32,
    pos: UVec2,
    emitted: u32,
    n: u32,
}

impl PointIter {
    fn new(area: Rect, n: u32) -> Self {
        let aspect_ratio = area.width() / area.height();
        let k = ((n as f32) * aspect_ratio).sqrt().ceil() as _;
        let l = (n + k - 1) / k;

        let dv = (area.max - area.min) / (vec2(k as f32, l as f32) - 1.0);

        Self {
            min: area.min,
            dv,
            k,
            pos: uvec2(0, 0),
            emitted: 0,
            n,
        }
    }
}

impl Iterator for PointIter {
    type Item = Vec2;

    fn next(&mut self) -> Option<Self::Item> {
        if self.emitted >= self.n {
            return None;
        }

        let z = self.min + self.pos.as_vec2() * self.dv;
        self.pos.y += 1;
        if self.pos.y == self.k {
            self.pos.y = 0;
            self.pos.x += 1;
        }

        self.emitted += 1;
        Some(z)
    }
}

impl Default for ConfigIter {
    fn default() -> Self {
        Self {
            goals_per_frame_range: vec![1, 2, 3],
            obstacle_offsets: (0..)
                .take(100)
                .map(|it| it as f32 * (2.0_f32.log10() + 3.0) / 100.0 - 3.0)
                .map(|it| 10.0_f32.powf(it))
                .collect(),
            trial_vector_dissipations: (0..).take(10).map(|it| it as f32 / 10.0).collect(),
            progression: (0, 0, 0),
        }
    }
}

impl Iterator for ConfigIter {
    type Item = VectorSolverConfig;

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
        Some(VectorSolverConfig {
            goals_per_frame: gpf,
            obstacle_offset: of,
            trial_vector_dissipation: tvd,
        })
    }
}

fn save_result_on_dump_in_image<T: DerefMut<Target = Vec2> + Resource>(
    dump: On<DumpEvent>,
    mut point_iter: ResMut<PointIter>,
    mut output_image: NonSendMut<OutputTexture>,
    mut output: NonSendMut<Output>,
    mut app_exit_writer: MessageWriter<AppExit>,
    mut timeout: ResMut<Timeout>,
    mut point: ResMut<T>,
) -> bevy::ecs::error::Result {
    let pixel_color = match &*dump {
        DumpEvent::OnTimeout => 0.0,
        &DumpEvent::OnResult {
            solved: true,
            length,
        } => length,
        &DumpEvent::OnResult { solved: false, .. } => 0.0,
    };

    let stamp = libheatmap::heatmap::HeatmapStamp::r#gen(1);
    let y = output_image.height - point_iter.pos.y + 1;
    output_image
        .heatmap
        .add_weighted_point_with_stamp(point_iter.pos.x, y, pixel_color, &stamp);

    if point_iter.emitted % 10 == 0 {
        print!(
            "> {:.3}%\t\t\r",
            point_iter.emitted as f32 / point_iter.n as f32 * 100.0
        );
        stdout().flush()?;
    }

    if let Some(next) = point_iter.next() {
        **point = next;
        timeout.reset();
    } else {
        let buffer = output_image.heatmap.render_default();
        let image =
            ImageBuffer::<Rgba<_>, _>::from_raw(output_image.width, output_image.height, &*buffer)
                .ok_or("Corrupted image buffer")?;
        image.write_with_encoder(PngEncoder::new(&mut output.0))?;
        app_exit_writer.write(AppExit::Success);
    }

    Ok(())
}

fn save_result_on_dump_in_file(
    dump: On<DumpEvent>,
    mut output: NonSendMut<Output>,
    mut config_iter: ResMut<ConfigIter>,
    mut config: ResMut<VectorSolverConfig>,
    mut app_exit_writer: MessageWriter<AppExit>,
    mut timeout: ResMut<Timeout>,
) -> bevy::ecs::error::Result {
    #[derive(Debug, Serialize)]
    struct Entry {
        trial_vector_dissipation: f32,
        obstacle_offset: f32,
        goals_per_iteration: usize,
        elapsed: Option<u128>,
        length: Option<f32>,
    }

    let solution = match &*dump {
        DumpEvent::OnTimeout => Solution::OutOfTime,
        &DumpEvent::OnResult {
            solved: true,
            length,
            ..
        } => Solution::Ready { length },
        &DumpEvent::OnResult { solved: false, .. } => Solution::Unsolvable,
    };

    serde_json::to_writer(
        &mut output.0,
        &Entry {
            goals_per_iteration: config.goals_per_frame,
            obstacle_offset: config.obstacle_offset,
            trial_vector_dissipation: config.trial_vector_dissipation,
            elapsed: match solution {
                Solution::OutOfTime => None,
                _ => Some(timeout.elapsed().as_nanos()),
            },
            length: match solution {
                Solution::Ready { length, .. } => Some(length),
                _ => None,
            },
        },
    )?;
    writeln!(&mut output.0)?;

    if let Some(next) = config_iter.next() {
        *config = next;
        timeout.reset();
    } else {
        app_exit_writer.write(AppExit::Success);
    }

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
