use std::{path::PathBuf, time::Duration};

use clap::{Args, Parser, Subcommand, ValueEnum};
use clap_stdin::FileOrStdout;
use serde::{Deserialize, Serialize};

#[derive(Debug, Subcommand)]
pub enum Mode {
    /// Launch a gui app to visualize work; used by default if no other option is present
    Gui,
    /// Iterate over a set of hyperparameters and create a report
    HyperHeadless(HyperHeadlessArgs),
    ImageHeadless(ImageHeadlessArgs),
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum MovablePoint {
    Start,
    End,
}

#[derive(Debug, Args)]
pub struct ImageHeadlessArgs {
    #[arg(long, default_value_t = 1)]
    pub goals_per_frame: usize,
    #[arg(long, default_value_t = 0.1)]
    pub obstacle_offset: f32,
    #[arg(long, default_value_t = 0.0)]
    pub trial_vector_dissipation: f32,
    /// Time interval for which a complete solution should fit
    #[arg(short, long, value_parser = humantime::parse_duration, default_value = "30ms")]
    pub timeout: Duration,
    /// Path to the file where gathered data will live (or `-` for stdin)
    #[arg(short, long, default_value = "-")]
    pub output: FileOrStdout,
    #[arg(default_value = "start")]
    pub point_to_move: MovablePoint,
    #[arg(default_value_t = 100)]
    pub width: u32,
    #[arg(default_value_t = 100)]
    pub height: u32,
}

#[derive(Debug, Args)]
pub struct HyperHeadlessArgs {
    /// Time interval for which a complete solution should fit
    #[arg(short, long, value_parser = humantime::parse_duration, default_value = "30ms")]
    pub timeout: Duration,
    /// Path to the file where gathered data will live (or `-` for stdin)
    #[arg(short, long, default_value = "-")]
    pub output: FileOrStdout,
}

#[derive(Debug, Parser)]
pub struct Cli {
    #[arg(required = true)]
    pub input_file_path: PathBuf,
    #[command(subcommand)]
    pub mode: Option<Mode>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[serde(rename = "Point")]
pub struct DataPoint {
    _type: String,
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[serde(tag = "type")]
pub enum Item {
    #[serde(rename_all = "camelCase")]
    Info {
        seed: usize,
        count_vertex: u64,
        density: u64,
        size: u64,
    },
    #[serde(rename_all = "camelCase")]
    StartPoint { x: f32, y: f32 },
    #[serde(rename_all = "camelCase")]
    EndPoint { x: f32, y: f32 },
    #[serde(rename_all = "camelCase")]
    Polygon { points: Vec<DataPoint> },
}
