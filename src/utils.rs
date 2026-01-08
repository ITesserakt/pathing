use bevy::math::bounding::RayCast2d;
use bevy::prelude::*;

#[derive(Debug, Clone)]
pub struct RayPolygonHit {
    pub point: Vec2,
    pub segment: Segment2d,
    #[allow(unused)]
    pub distance: f32,
}

#[inline(always)]
pub fn point_segment_distance_2d(p: Vec2, Segment2d { vertices: [a, b] }: Segment2d) -> f32 {
    let delta = f32::EPSILON.sqrt();
    let v1 = b - a;
    let v2 = p - a;

    if v1.length_squared() < delta {
        return v2.length();
    }

    let t = v1.dot(v2) / v1.length_squared();
    match t {
        ..0.0 => p.distance(a),
        1.0.. => p.distance(b),
        _ => p.distance(a + t * v1),
    }
}

#[inline(always)]
pub fn ray_segment_intersection_2d(
    cast: &RayCast2d,
    Segment2d { vertices: [a, b] }: Segment2d,
) -> Option<f32> {
    let delta = f32::EPSILON.sqrt();
    let v1 = cast.ray.origin - a;
    let v2 = b - a;
    let v3 = cast.ray.direction.perp();

    let dot = v2.dot(v3);
    if dot.abs() < delta {
        return None;
    }

    let t1 = v2.perp_dot(v1) / dot;
    let t2 = v1.dot(v3) / dot;

    if t1 > -delta && t1 <= cast.max + delta && t2 >= 0.0 && t2 <= 1.0 {
        return Some(t1);
    }
    None
}

pub trait TriangleExt {
    fn contains(&self, point: Vec2) -> bool;
    fn transformed_by(self, isometry: impl Into<Isometry2d>) -> Self;
}

impl TriangleExt for Triangle2d {
    #[inline(always)]
    fn contains(&self, point: Vec2) -> bool {
        let [a, b, c] = self.vertices;
        let det = b.perp_dot(c) - b.perp_dot(a) + c.perp_dot(a);
        if det.abs() < f32::EPSILON.sqrt() {
            return false;
        }
        let u = (c.perp_dot(a) + a.perp_dot(point) - c.perp_dot(point)) * det.signum();
        let v = (-b.perp_dot(a) - a.perp_dot(point) + b.perp_dot(point)) * det.signum();
        u >= 0.0 && v >= 0.0 && u + v <= det.abs()
    }

    #[inline(always)]
    fn transformed_by(self, isometry: impl Into<Isometry2d>) -> Self {
        let isometry = isometry.into();
        Self {
            vertices: self.vertices.map(|it| isometry.transform_point(it)),
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::{primitives::Segment2d, vec2};

    use crate::utils::point_segment_distance_2d;

    #[test]
    fn test_point_seg_dist() {
        let point = vec2(0.0, 1.0);
        let seg = Segment2d::new(vec2(-1.0, -1.0), vec2(1.0, 0.0));

        let dist = point_segment_distance_2d(point, seg);
        assert_eq!(dist, 1.3416408);
    }
}
