extern crate core;

use crate::config::{Cli, HyperHeadlessArgs, ImageHeadlessArgs, Mode};
use crate::headless::{HyperHeadlessPlugin, ImageHeadlessPlugin};
use crate::render::ViewerPlugin;
use crate::stepping::SteppingPlugin;
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::settings::{PowerPreference, RenderCreation, WgpuSettings};
use bevy::winit::WinitSettings;
use bevy_framepace::FramepacePlugin;
use clap::Parser;
use config::Item;
use pathing::domain::{EndPoint, GenerationInfo, Obstacle, StartPoint};
use pathing::vector::{VectorSolverPlugin, VectorSolverViewPlugin};
use std::fs::File;

mod config;
mod headless;
mod render;
mod stepping;

fn populate_app(app: &mut App, data: Vec<Item>) {
    for item in data {
        match item {
            Item::Info {
                seed,
                count_vertex,
                density,
                size,
            } => {
                app.insert_resource(GenerationInfo {
                    seed,
                    max_vertex_count: count_vertex,
                    density,
                    size,
                });
            }
            Item::StartPoint { x, y } => {
                app.insert_resource(StartPoint::new(x, y));
            }
            Item::EndPoint { x, y } => {
                app.insert_resource(EndPoint::new(x, y));
            }
            Item::Polygon { points } => {
                let result = Obstacle::new(points.into_iter().map(|it| vec2(it.x, it.y)));
                match result {
                    Ok((obstacle, _)) => {
                        app.world_mut().spawn(obstacle);
                    }
                    Err(e) => {
                        error!("Cannot add obstacle: {e}");
                        continue;
                    }
                }
            }
        }
    }
}

fn launch_gui_mode(app: &mut App) -> Result<AppExit, anyhow::Error> {
    Ok(app
        .add_plugins(DefaultPlugins.set(RenderPlugin {
            render_creation: RenderCreation::Automatic(WgpuSettings {
                power_preference: PowerPreference::LowPower,
                ..default()
            }),
            ..default()
        }))
        .insert_resource(WinitSettings::desktop_app())
        .add_plugins(FramepacePlugin)
        .add_plugins(ViewerPlugin)
        .add_plugins(VectorSolverPlugin)
        .add_plugins(VectorSolverViewPlugin)
        .add_plugins(SteppingPlugin)
        .run())
}

fn launch_hyper_headless_mode(
    app: &mut App,
    args: HyperHeadlessArgs,
) -> Result<AppExit, anyhow::Error> {
    let mut task_pool_options = TaskPoolOptions::default();
    task_pool_options.io.max_threads = 1;
    task_pool_options.async_compute.max_threads = 1;

    Ok(app
        .add_plugins(MinimalPlugins.set(TaskPoolPlugin { task_pool_options }))
        .add_plugins(VectorSolverPlugin)
        .add_plugins(HyperHeadlessPlugin(args))
        .run())
}

fn launch_image_headless_mode(
    app: &mut App,
    args: ImageHeadlessArgs,
) -> Result<AppExit, anyhow::Error> {
    let mut task_pool_options = TaskPoolOptions::default();
    task_pool_options.io.max_threads = 1;
    task_pool_options.async_compute.max_threads = 1;

    Ok(app
        .add_plugins(MinimalPlugins.set(TaskPoolPlugin { task_pool_options }))
        .add_plugins(VectorSolverPlugin)
        .add_plugins(ImageHeadlessPlugin(args))
        .run())
}

fn main() -> Result<AppExit, anyhow::Error> {
    let cli = Cli::parse();
    let data = serde_json::from_reader(File::open(cli.input_file_path)?)?;
    let mut app = App::new();
    populate_app(&mut app, data);

    match cli.mode {
        None => launch_gui_mode(&mut app),
        Some(Mode::Gui) => launch_gui_mode(&mut app),
        Some(Mode::HyperHeadless(args)) => launch_hyper_headless_mode(&mut app, args),
        Some(Mode::ImageHeadless(args)) => launch_image_headless_mode(&mut app, args),
    }
}
