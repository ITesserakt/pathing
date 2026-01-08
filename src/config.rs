use std::path::PathBuf;

use clap::{Parser, ValueEnum};
use serde::{Deserialize, Serialize};

#[derive(Debug, ValueEnum, Clone, Copy)]
pub enum Mode {
    /// Launch a gui app to visualize work
    Gui,
    /// Iterate over a set of hyperparameters and create a report
    Headless,
}

#[derive(Debug, Parser)]
pub struct Cli {
    #[arg(required = true)]
    pub input_file_path: PathBuf,
    #[arg(short, long, default_value = "gui")]
    pub mode: Mode,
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
