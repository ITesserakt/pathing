use crate::utils::{RayPolygonHit, TriangleExt, ray_segment_intersection_2d};
use anyhow::bail;
use bevy::asset::RenderAssetUsages;
use bevy::math::bounding::RayCast2d;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::{
    camera::primitives::Aabb,
    ecs::{lifecycle::HookContext, world::DeferredWorld},
    math::bounding::{Aabb2d, BoundingVolume},
    prelude::*,
};
use i_overlay::i_shape::source::resource::ShapeResource;
use lyon_tessellation::geometry_builder::MaxIndex;
use lyon_tessellation::math::point;
use lyon_tessellation::path::Path;
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillTessellator, FillVertex, VertexBuffers, VertexId,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

#[derive(Debug, Resource)]
#[allow(dead_code)]
pub struct GenerationInfo {
    pub seed: usize,
    pub max_vertex_count: u64,
    pub density: u64,
    pub size: u64,
}

#[derive(Debug, Resource, Deref, DerefMut)]
pub struct StartPoint(Vec2);
#[derive(Debug, Resource, Deref, DerefMut)]
pub struct EndPoint(Vec2);

#[derive(Debug)]
struct Edge(u16, u16);

impl Edge {
    fn new((a, b): (u16, u16)) -> Self {
        Self(a, b)
    }
}

impl PartialEq for Edge {
    fn eq(&self, other: &Self) -> bool {
        std::cmp::min(self.0, self.1) == std::cmp::min(other.0, other.1)
            && std::cmp::max(self.0, self.1) == std::cmp::max(other.0, other.1)
    }
}

impl Eq for Edge {}

impl Hash for Edge {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::cmp::min(self.0, self.1).hash(state);
        std::cmp::max(self.0, self.1).hash(state);
    }
}

#[derive(Debug, Component)]
#[component(immutable)]
#[component(on_insert = Obstacle::on_insert, on_remove = Obstacle::on_remove)]
pub struct Obstacle {
    triangles: VertexBuffers<[f32; 2], u16>,
    boundary_edges: Vec<(u16, u16)>,
    aabb: Aabb2d,
    original_path: Vec<[f32; 2]>,
}

pub struct ObstacleMeshBuilder(Cell<VertexBuffers<Vec3A, u16>>);

#[derive(Debug, Resource, Deref, DerefMut)]
pub struct SearchArea(pub Aabb2d);

impl Obstacle {
    pub fn new(path: impl IntoIterator<Item = Vec2>) -> anyhow::Result<(Self, Vec2)> {
        let mut path = path.into_iter().collect::<Vec<_>>();
        let aabb = Aabb2d::from_point_cloud(Isometry2d::IDENTITY, &path);
        let center = aabb.center();
        path.iter_mut().for_each(|it| *it -= center);
        let geometry = ObstacleMeshBuilder::tessellate(&path)?;
        let boundary_edges = Self::boundary_indices(&geometry.indices);

        Ok((
            Self {
                triangles: geometry,
                boundary_edges,
                aabb,
                original_path: path
                    .into_iter()
                    .map(|it| [it.x + center.x, it.y + center.y])
                    .collect(),
            },
            center,
        ))
    }

    fn boundary_indices(indices: &[u16]) -> Vec<(u16, u16)> {
        let mut edge_counts = HashMap::new();
        let iter = indices.chunks_exact(3);
        debug_assert_eq!(iter.remainder().len(), 0);

        iter.flat_map(|it| [(it[0], it[1]), (it[1], it[2]), (it[2], it[0])])
            .map(|it| Edge::new(it))
            .for_each(|edge| *edge_counts.entry(edge).or_insert(0) += 1);

        edge_counts
            .into_iter()
            .filter(|(_, count)| *count == 1)
            .map(|it| (it.0.0, it.0.1))
            .collect()
    }

    pub fn edges(&self) -> impl Iterator<Item = Segment2d> {
        self.boundary_edges
            .iter()
            .map(|&(a, b)| Segment2d::new(self.vertex(a), self.vertex(b)))
    }

    #[inline(always)]
    fn vertex(&self, index: u16) -> Vec2 {
        Vec2::from(self.triangles.vertices[index as usize])
    }

    pub fn all_edges(&self) -> impl Iterator<Item = Segment2d> {
        let mut unique_edges = HashSet::new();

        self.triangles
            .indices
            .chunks_exact(3)
            .flat_map(|it| [(it[0], it[1]), (it[1], it[2]), (it[2], it[0])])
            .map(|it| Edge::new(it))
            .for_each(|edge| {
                unique_edges.insert(edge);
            });

        unique_edges
            .into_iter()
            .map(|it| Segment2d::new(self.vertex(it.0), self.vertex(it.1)))
    }

    pub fn contains(&self, point: Vec2, isometry: Isometry2d) -> bool {
        let iter = self.triangles.indices.chunks_exact(3);
        debug_assert_eq!(iter.remainder().len(), 0);
        iter.map(|it| Triangle2d::new(self.vertex(it[0]), self.vertex(it[1]), self.vertex(it[2])))
            .map(|it| it.transformed_by(isometry))
            .any(|triangle| triangle.contains(point))
    }

    pub fn ray_intersection(
        &self,
        isometry: Isometry2d,
        cast: &RayCast2d,
    ) -> impl Iterator<Item = RayPolygonHit> {
        self.boundary_edges
            .iter()
            .map(|&(a, b)| [self.vertex(a), self.vertex(b)])
            .map(move |[a, b]| Segment2d::new(a, b).transformed(isometry))
            .filter_map(|it| {
                let t = ray_segment_intersection_2d(cast, it)?;
                Some(RayPolygonHit {
                    point: cast.ray.origin + t * cast.ray.direction,
                    segment: it,
                    distance: t,
                })
            })
    }

    fn on_insert(mut world: DeferredWorld, ctx: HookContext) {
        let this: &Obstacle = world.entity(ctx.entity).components::<&Obstacle>();
        let center = this.aabb.center();
        let aabb = this.aabb.translated_by(-center);
        let aabb = Aabb::from_min_max(aabb.min.extend(0.0), aabb.max.extend(0.0));
        let transform = Transform::from_translation(center.extend(0.0));

        world
            .commands()
            .entity(ctx.entity)
            .insert((transform, aabb));
    }

    fn on_remove(mut world: DeferredWorld, ctx: HookContext) {
        if let Ok(mut entity) = world.commands().get_entity(ctx.entity) {
            entity.try_remove::<(Transform, Aabb)>();
        }
    }
}

impl ShapeResource<[f32; 2], f32> for Obstacle {
    type ResourceIter<'a> = std::iter::Once<&'a [[f32; 2]]>;

    fn iter_paths(&self) -> Self::ResourceIter<'_> {
        std::iter::once(self.original_path.as_slice())
    }
}

impl ObstacleMeshBuilder {
    fn tessellate<I: MaxIndex + From<VertexId> + std::ops::Add>(
        points: &[Vec2],
    ) -> anyhow::Result<VertexBuffers<[f32; 2], I>> {
        let Some(first) = points.first() else {
            bail!("Polygon contains no points")
        };

        let mut path_builder = Path::builder();
        path_builder.begin(point(first.x, first.y));
        for &Vec2 { x, y } in &points[1..] {
            path_builder.line_to(point(x, y));
        }
        path_builder.end(false);
        let path = path_builder.build();

        let mut geometry = VertexBuffers::new();
        let mut tessellator = FillTessellator::new();
        let mut builder = BuffersBuilder::new(&mut geometry, |v: FillVertex| {
            let pos = v.position();
            [pos.x, pos.y]
        });
        tessellator.tessellate_path(&path, &FillOptions::default(), &mut builder)?;

        Ok(geometry)
    }
}

impl Meshable for Obstacle {
    type Output = ObstacleMeshBuilder;

    fn mesh(&self) -> Self::Output {
        let geometry = VertexBuffers {
            vertices: self
                .triangles
                .vertices
                .iter()
                .map(|&[x, y]| Vec3A::new(x, y, 0.0))
                .collect(),
            indices: self.triangles.indices.clone(),
        };
        ObstacleMeshBuilder(Cell::new(geometry))
    }
}

impl MeshBuilder for ObstacleMeshBuilder {
    fn build(&self) -> Mesh {
        let geometry = self.0.take();
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::all());
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, geometry.vertices);
        mesh.insert_indices(Indices::U16(geometry.indices));
        mesh
    }
}

impl StartPoint {
    pub fn new(x: f32, y: f32) -> Self {
        Self(vec2(x, y))
    }
}

impl EndPoint {
    pub fn new(x: f32, y: f32) -> Self {
        Self(vec2(x, y))
    }
}

impl Default for SearchArea {
    fn default() -> Self {
        Self(Aabb2d::new(Vec2::ZERO, Vec2::ZERO))
    }
}

#[cfg(test)]
mod tests {
    use crate::domain::Obstacle;
    use bevy::math::bounding::RayCast2d;
    use bevy::prelude::*;

    #[test]
    fn test_intersection() {
        let (obstacle, center) = Obstacle::new(
            [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(a, b)| Vec2::new(a, b)),
        )
        .unwrap();
        let isometry = Isometry2d::from_translation(center);

        {
            let cast = RayCast2d::new(vec2(-1.0, 0.5), Dir2::X, f32::INFINITY);
            let hits = obstacle
                .ray_intersection(isometry, &cast)
                .map(|it| it.point)
                .collect::<Vec<_>>();
            assert_eq!(hits.len(), 2);
            assert!(hits.contains(&vec2(1.0, 0.5)));
            assert!(hits.contains(&vec2(0.0, 0.5)));
        }
        {
            let cast = RayCast2d::new(vec2(1.0, -1.0), Dir2::Y, f32::INFINITY);
            let hits = obstacle
                .ray_intersection(isometry, &cast)
                .map(|it| it.point)
                .collect::<Vec<_>>();
            assert_eq!(hits.len(), 2);
            assert!(hits.contains(&vec2(1.0, 0.0)));
            assert!(hits.contains(&vec2(1.0, 1.0)));
        }
        {
            let cast = RayCast2d::new(vec2(0.6, -0.2), Dir2::Y, 0.4);
            let hits = obstacle
                .ray_intersection(isometry, &cast)
                .map(|it| it.point)
                .collect::<Vec<_>>();
            assert_eq!(hits.len(), 1);
            assert!(hits.contains(&vec2(0.6, 0.0)));
        }
    }

    #[test]
    fn test_contains() {
        let (obstacle, center) = Obstacle::new(
            [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (-1.0, 1.0)].map(|(a, b)| Vec2::new(a, b)),
        )
        .unwrap();
        let isometry = Isometry2d::from_translation(center);

        {
            let point = vec2(0.2, 0.3);
            assert!(obstacle.contains(point, isometry));
        }
        {
            let point = vec2(1.0, 0.0);
            assert!(obstacle.contains(point, isometry));
        }
        {
            let point = vec2(5.0, 2.0);
            assert!(!obstacle.contains(point, isometry));
        }
    }
}
