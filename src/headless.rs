use std::{fs::File, io::Write, ops::Range, time::Duration};

use bevy::prelude::*;
use pathing::vector::{RunState, VectorSolverConfig, VectorSolverProperties};
use serde::Serialize;

pub struct HeadlessPlugin;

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
    OnResult {
        elapsed: Duration,
        solved: bool,
        length: f32,
    },
}

#[derive(Debug)]
enum Solution {
    OutOfTime,
    Unsolvable { elapsed: Duration },
    Ready { elapsed: Duration, length: f32 },
}

#[derive(Debug, Resource)]
struct Output(File);

impl Plugin for HeadlessPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ConfigIter>()
            .insert_resource(Timeout(Timer::from_seconds(0.03, TimerMode::Once)))
            .insert_resource(Output(File::create("data.json").unwrap()))
            .add_systems(Startup, enable_solver)
            .add_systems(Startup, populate_initial_config)
            .add_systems(Last, tick_timeout)
            .add_systems(Last, send_dump_on_timeout)
            .add_systems(Last, send_dump_on_result)
            .add_observer(save_result_on_dump)
            .add_observer(log_on_dump);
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

fn send_dump_on_result(
    props: Res<VectorSolverProperties>,
    mut timeout: ResMut<Timeout>,
    mut commands: Commands,
) {
    if matches!(
        props.solved,
        pathing::vector::Solution::Ready | pathing::vector::Solution::Unsolvable
    ) {
        commands.trigger(DumpEvent::OnResult {
            elapsed: props.time_to_solve,
            solved: props.solved == pathing::vector::Solution::Ready,
            length: props.path_length,
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
struct F32Range {
    start: f32,
    end: f32,
    step: f32,
}

#[derive(Debug, Resource, Clone)]
struct ConfigIter {
    goals_per_frame_range: Range<usize>,
    obstacle_offset_range: F32Range,
    trial_vector_dissipation_range: F32Range,
    progression: (usize, usize, usize),
}

impl Default for ConfigIter {
    fn default() -> Self {
        Self {
            goals_per_frame_range: 1..4,
            obstacle_offset_range: F32Range {
                start: 0.0,
                end: 2.0,
                step: 1e-3,
            },
            trial_vector_dissipation_range: F32Range {
                start: 0.0,
                end: 1.0,
                step: 0.1,
            },
            progression: (0, 0, 0),
        }
    }
}

impl Iterator for F32Range {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.start < self.end {
            let result = self.start;
            self.start += self.step;
            Some(result)
        } else {
            None
        }
    }

    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.start += self.step * n as f32;
        self.next()
    }
}

impl Iterator for ConfigIter {
    type Item = VectorSolverConfig;

    fn next(&mut self) -> Option<Self::Item> {
        let tvd = match self
            .trial_vector_dissipation_range
            .clone()
            .nth(self.progression.0)
        {
            Some(gpf) => gpf,
            None => {
                self.progression.0 = 0;
                self.progression.1 += 1;
                print!("|");
                self.trial_vector_dissipation_range.start
            }
        };

        let of = match self.obstacle_offset_range.clone().nth(self.progression.1) {
            Some(of) => of,
            None => {
                self.progression.1 = 0;
                self.progression.2 += 1;
                println!();
                self.obstacle_offset_range.start
            }
        };

        let gpf = match self.goals_per_frame_range.clone().nth(self.progression.2) {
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

fn log_on_dump(dump: On<DumpEvent>) {
    match &*dump {
        DumpEvent::OnTimeout => print!("t"),
        DumpEvent::OnResult { .. } => print!("."),
    };
}

fn save_result_on_dump(
    dump: On<DumpEvent>,
    mut output: ResMut<Output>,
    mut config_iter: ResMut<ConfigIter>,
    mut config: ResMut<VectorSolverConfig>,
    mut app_exit_writer: MessageWriter<AppExit>,
    mut timeout: ResMut<Timeout>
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
            elapsed,
            solved: true,
            length,
        } => Solution::Ready { elapsed, length },
        &DumpEvent::OnResult {
            elapsed,
            solved: false,
            ..
        } => Solution::Unsolvable { elapsed },
    };

    serde_json::to_writer(
        &mut output.0,
        &Entry {
            goals_per_iteration: config.goals_per_frame,
            obstacle_offset: config.obstacle_offset,
            trial_vector_dissipation: config.trial_vector_dissipation,
            elapsed: Some(timeout.elapsed().as_nanos()),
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
    use crate::headless::{ConfigIter, F32Range};

    #[test]
    fn test_f32_range_nth() {
        let mut iter = F32Range {
            start: 1.0,
            end: 3.0,
            step: 1.0,
        };

        let first = iter.nth(1);
        assert_eq!(first, Some(2.0));
        assert_eq!(iter.next(), None);
    }

    #[test]
    fn test_config_iteration() {
        let iter = ConfigIter {
            goals_per_frame_range: 1..3,
            obstacle_offset_range: F32Range {
                start: 1.0,
                end: 3.0,
                step: 1.0,
            },
            trial_vector_dissipation_range: F32Range {
                start: 1.0,
                end: 3.0,
                step: 1.0,
            },
            progression: (0, 0, 0),
        };

        assert_eq!(iter.count(), 8);
    }
}
