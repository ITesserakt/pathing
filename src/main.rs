extern crate core;

use crate::render::ViewerPlugin;
use crate::stepping::SteppingPlugin;
use anyhow::bail;
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::settings::{PowerPreference, RenderCreation, WgpuSettings};
use bevy::winit::WinitSettings;
use bevy_framepace::FramepacePlugin;
use config::Item;
use pathing::domain::{EndPoint, GenerationInfo, Obstacle, StartPoint};
use pathing::vector::VectorSolverPlugin;
use std::env;
use std::fs::File;

mod config;
mod render;
mod stepping;

fn main() -> Result<AppExit, anyhow::Error> {
    let mut args = env::args();
    let _ = args.next();
    let Some(input_file_path) = args.next() else {
        bail!("Expected a path to input file as first argument");
    };
    let data: Vec<Item> = serde_json::from_reader(File::open(input_file_path)?)?;
    let mut app = App::new();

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
        .add_plugins(SteppingPlugin)
        .run())
}
