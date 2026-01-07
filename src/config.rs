use serde::{Serialize, Deserialize};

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

