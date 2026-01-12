use bevy::asset::{embedded_asset, load_embedded_asset};
use bevy::ecs::query::QueryData;
use bevy::feathers::FeathersPlugins;
use bevy::feathers::controls::{SliderProps, checkbox, slider};
use bevy::feathers::dark_theme::create_dark_theme;
use bevy::feathers::theme::UiTheme;
use bevy::ui_widgets::{
    SliderPrecision, SliderStep, ValueChange, checkbox_self_update, observe, slider_self_update,
};
use bevy::{
    camera::primitives::Aabb,
    math::bounding::{Aabb2d, BoundingVolume},
    prelude::*,
};
use pathing::domain::{EndPoint, Obstacle, SearchArea, StartPoint};
use pathing::vector::{self, Solution};
use std::fmt::Write;
use std::time::Duration;

#[derive(Debug, Default, Reflect, GizmoConfigGroup)]
struct SearchAreaGizmoGroup;
#[derive(Debug, Component)]
struct Interactable;

#[derive(Debug, Component)]
enum Endpoint {
    Start,
    End,
}

#[derive(Debug, Component)]
#[require(Text)]
struct PositionXOutMonitor;
#[derive(Debug, Component)]
#[require(Text)]
struct PositionYOutMonitor;
#[derive(Debug, Component)]
#[require(Text)]
struct DistanceOutMonitor;
#[derive(Debug, Component)]
#[require(Text)]
struct GoalsOutMonitor;
#[derive(Debug, Component)]
#[require(Text, TextColor)]
struct SolvedOutMonitor;
#[derive(Debug, Component)]
#[require(Text)]
struct SolutionTimeOutMonitor;
#[derive(Debug, Resource, Default, Eq, PartialEq)]
struct ShowNormalsInMonitor(bool);

pub struct ViewerPlugin;

impl Plugin for ViewerPlugin {
    fn build(&self, app: &mut App) {
        let mut theme = create_dark_theme();
        theme.color.insert(
            bevy::feathers::tokens::CHECKBOX_BG,
            Color::oklcha(0.2866, 0.0072, 285.93, 1.0),
        );

        app.add_plugins(MeshPickingPlugin)
            .add_plugins(FeathersPlugins)
            .insert_resource(UiTheme(theme))
            .init_resource::<ShowNormalsInMonitor>()
            .init_resource::<SearchArea>()
            .init_gizmo_group::<SearchAreaGizmoGroup>()
            .add_systems(
                Startup,
                (spawn_obstacle_meshes, startup, spawn_endpoint_mesh),
            )
            .add_systems(
                PreUpdate,
                (
                    update_search_area.run_if(
                        resource_changed::<StartPoint>
                            .or(resource_changed::<EndPoint>)
                            .or(any_match_filter::<(Changed<Transform>, With<Obstacle>)>),
                    ),
                    set_default_font,
                ),
            )
            .add_systems(
                PreUpdate,
                update_config
                    .run_if(resource_changed::<StartPoint>.or(resource_changed::<EndPoint>)),
            )
            .add_systems(Last, apply_zoom)
            .add_systems(
                Update,
                (
                    draw_search_area,
                    draw_obstacle_debug_view.run_if(resource_equals(ShowNormalsInMonitor(true))),
                ),
            )
            .add_systems(
                FixedUpdate,
                (
                    update_coords::<PositionXOutMonitor>(|v, buf| {
                        buf.clear();
                        _ = write!(buf, "{:.2}", v.x);
                    }),
                    update_coords::<PositionYOutMonitor>(|v, buf| {
                        buf.clear();
                        _ = write!(buf, "{:.2}", v.y);
                    }),
                    update_endpoint,
                    update_properties::<DistanceOutMonitor, &mut Text>(|p, _, mut output| {
                        output.0.clear();
                        _ = write!(output.0, "{:.2}", p.total_length);
                    }),
                    update_properties::<GoalsOutMonitor, &mut Text>(|p, _, mut output| {
                        output.0.clear();
                        _ = write!(output.0, "{}", p.total_goals);
                    }),
                    update_properties::<SolvedOutMonitor, (&mut Text, &mut TextColor)>(
                        |_, s, (mut output, mut color)| {
                            output.0.clear();
                            let (t, c) = match s {
                                Solution::Pending => ("???", Color::WHITE),
                                Solution::Ready => ("yes", Srgba::GREEN.into()),
                                Solution::Unsolvable => ("no", Srgba::RED.into()),
                                Solution::Disabled => ("???", Color::WHITE.darker(0.3)),
                            };
                            output.clear();
                            output.push_str(t);
                            color.0 = c;
                        },
                    ),
                    update_properties::<SolutionTimeOutMonitor, &mut Text>(|p, _, mut output| {
                        fn pick_appropriate_suffix(dur: Duration) -> (f32, &'static str) {
                            if dur < Duration::from_secs(1) {
                                (dur.as_secs_f32() * 1000.0, "ms")
                            } else if dur < Duration::from_secs(60) {
                                (dur.as_secs_f32(), "s")
                            } else if dur < Duration::from_secs(3600) {
                                (dur.as_secs_f32() / 60.0, "min")
                            } else {
                                (dur.as_secs_f32() / 3600.0, "h")
                            }
                        }

                        output.0.clear();
                        let (value, suffix) = pick_appropriate_suffix(p.total_duration);
                        _ = write!(output.0, "{:.2}{}", value, suffix)
                    }),
                ),
            )
            .add_observer(highlight_obstacle)
            .add_observer(dehighlight_obstacle)
            .add_observer(update_interactable_object);

        embedded_asset!(app, "../assets/Comic Sans MS.ttf");
    }
}

#[derive(Debug, Component)]
#[require(TextFont)]
pub struct NoDefaultFont;

fn set_default_font(
    texts: Query<&mut TextFont, (With<Text>, Added<TextFont>, Without<NoDefaultFont>)>,
    asset_server: Res<AssetServer>,
) {
    let font = load_embedded_asset!(&*asset_server, "../assets/Comic Sans MS.ttf");
    for mut text_font in texts {
        text_font.font = font.clone();
    }
}

fn update_search_area(
    obstacles: Query<(&Transform, &Aabb), With<Obstacle>>,
    start: Res<StartPoint>,
    end: Res<EndPoint>,
    mut search_area: ResMut<SearchArea>,
) {
    let outer_aabb = Aabb2d {
        min: start.min(**end),
        max: start.max(**end),
    };
    **search_area = obstacles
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
}

fn update_config(
    start: Res<StartPoint>,
    end: Res<EndPoint>,
    mut config: Single<&mut vector::Config>,
) {
    config.start_point = **start;
    config.end_point = **end;
}

fn highlight_obstacle(
    highlighted: On<Pointer<Over>>,
    mut obstacles: Query<&mut MeshMaterial2d<ColorMaterial>, With<Obstacle>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    let Ok(mut material) = obstacles.get_mut(highlighted.entity) else {
        return;
    };

    material.0 = materials.add(Color::WHITE.darker(0.8));
}

fn apply_zoom(
    camera: Single<(&Camera, &GlobalTransform, &mut Transform)>,
    search_area: Res<SearchArea>,
) {
    let (camera, global_transform, mut transform) = camera.into_inner();
    const VISIBILITY_MARGIN: f32 = 0.9;

    let Some(camera_center) = camera.ndc_to_world(global_transform, Vec3::ZERO) else {
        return;
    };
    let Some(camera_corner) = camera.ndc_to_world(
        global_transform,
        vec3(VISIBILITY_MARGIN, VISIBILITY_MARGIN, 0.0),
    ) else {
        return;
    };
    let scale = search_area.half_size() / (camera_corner.xy() - camera_center.xy())
        * global_transform.scale().xy();
    if !scale.is_finite() {
        return;
    }

    transform.scale = Vec2::splat(scale.max_element()).extend(1.0);
    transform.translation = search_area.center().extend(0.0);
}

fn dehighlight_obstacle(
    highlighted: On<Pointer<Out>>,
    mut obstacles: Query<&mut MeshMaterial2d<ColorMaterial>, With<Obstacle>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    let Ok(mut material) = obstacles.get_mut(highlighted.entity) else {
        return;
    };

    material.0 = materials.add(Color::WHITE);
}

fn update_interactable_object(
    drag: On<Pointer<Drag>>,
    mut obstacles: Query<&mut Transform, With<Interactable>>,
    camera: Single<(&Camera, &GlobalTransform)>,
) {
    let Ok(mut transform) = obstacles.get_mut(drag.entity) else {
        return;
    };
    let delta = drag.delta.extend(0.0) * camera.1.scale() * vec3(1.0, -1.0, 1.0);
    if drag.button == PointerButton::Primary {
        transform.translation += delta;
    } else if drag.button == PointerButton::Secondary {
        transform.rotate_z(0.1 * delta.x);
    };
}

fn update_endpoint(
    query: Populated<(&Transform, &Endpoint), Changed<Transform>>,
    mut start: ResMut<StartPoint>,
    mut end: ResMut<EndPoint>,
) {
    for (transform, item) in query {
        match item {
            Endpoint::Start => **start = transform.translation.xy(),
            Endpoint::End => **end = transform.translation.xy(),
        }
    }
}

fn draw_search_area(search_area: Res<SearchArea>, mut gizmos: Gizmos<SearchAreaGizmoGroup>) {
    let center = search_area.center();
    let size = search_area.half_size() * 2.0;
    gizmos.rect_2d(
        Isometry2d::from_translation(center),
        size,
        LinearRgba::gray(0.5),
    );
}

#[allow(dead_code)]
fn draw_obstacle_debug_view(obstacles: Query<(&Transform, &Obstacle)>, mut gizmos: Gizmos) {
    for (transform, obstacle) in obstacles {
        let isometry = Isometry2d::new(
            transform.translation.xy(),
            transform.rotation.to_euler(EulerRot::ZYZ).0.into(),
        );
        for edge in obstacle.edges() {
            let edge = edge.transformed(isometry);
            let middle = edge.center();
            let rotation = edge.left_normal().rotation_from_x();
            let isometry = Isometry2d::new(middle, rotation);
            let start = isometry.transform_point(Vec2::ZERO);
            let end = isometry.transform_point(2.0 * Vec2::X);
            gizmos.arrow_2d(start, end, Srgba::RED);
        }

        gizmos.circle_2d(transform.translation.xy(), 0.5, Color::WHITE);

        for edge in obstacle.all_edges() {
            let edge = edge.transformed(isometry);
            gizmos.line_2d(edge.point1(), edge.point2(), Color::WHITE);
        }
    }
}

fn spawn_obstacle_meshes(
    obstacles: Query<(Entity, &Obstacle)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut commands: Commands,
) {
    for (id, obstacle) in obstacles {
        commands.entity(id).insert((
            Mesh2d(meshes.add(obstacle.mesh())),
            MeshMaterial2d(materials.add(Color::WHITE)),
            Pickable::default(),
            Interactable,
        ));
    }
}

fn spawn_endpoint_mesh(
    start: Res<StartPoint>,
    end: Res<EndPoint>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut commands: Commands,
) {
    let mut robot = |endpoint, pos: Vec2, color| {
        (
            endpoint,
            Transform::from_translation(pos.extend(0.0)),
            Mesh2d(meshes.add(Circle::new(1.0))),
            MeshMaterial2d(materials.add(Color::from(color))),
            Interactable,
        )
    };

    commands.spawn(robot(Endpoint::Start, **start, Srgba::GREEN));
    commands.spawn(robot(Endpoint::End, **end, Srgba::BLUE));
}

fn update_coords<T: Component>(
    mut fmt: impl FnMut(Vec2, &mut String),
) -> impl FnMut(Single<&Window>, Single<&mut Text, With<T>>, Single<(&Camera, &GlobalTransform)>) {
    move |window, output, camera| {
        let mut output = output.into_inner();
        let Some(cursor_position) = window.cursor_position() else {
            output.0.clear();
            return;
        };
        let Ok(world_coords) = camera.0.viewport_to_world_2d(camera.1, cursor_position) else {
            output.0.clear();
            return;
        };

        fmt(world_coords, &mut output.0);
    }
}

fn update_properties<T: Component, V: QueryData>(
    mut fmt: impl FnMut(&vector::Properties, &vector::Solution, V::Item<'_, '_>),
) -> impl FnMut(
    Single<V, With<T>>,
    Single<
        (&vector::Properties, &vector::Solution),
        Or<(Changed<vector::Properties>, Changed<vector::Solution>)>,
    >,
) {
    move |output, props| fmt(props.0, props.1, output.into_inner())
}

fn startup(mut store: ResMut<GizmoConfigStore>, mut commands: Commands) {
    let (config, _) = store.config_mut::<SearchAreaGizmoGroup>();
    config.line.style = GizmoLineStyle::Dashed {
        gap_scale: 5.0,
        line_scale: 5.0,
    };
    config.line.joints = GizmoLineJoint::Bevel;
    commands.spawn(Camera2d);

    commands.spawn(vector::Config {
        goals_per_iteration: 1,
        obstacle_offset: 0.1,
        trial_vector_dissipation: 0.0,
        start_point: Vec2::ZERO,
        end_point: Vec2::ZERO,
    });

    fn drawer(title: impl Into<String>, content: impl Bundle, background: Color) -> impl Bundle {
        (
            Node {
                margin: UiRect::all(px(8)),
                border: UiRect::all(px(2)),
                display: Display::Grid,
                grid_template_columns: vec![GridTrack::auto(), GridTrack::px(40.0)],
                ..default()
            },
            Pickable::default(),
            BorderRadius::all(px(12)),
            BorderColor::all(Color::WHITE),
            BackgroundColor(background),
            UiTransform::IDENTITY,
            children![
                content,
                (
                    Node {
                        border: UiRect::left(px(2)),
                        padding: UiRect::all(px(4)),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                    BorderColor::all(Color::WHITE),
                    BorderRadius::right(px(12)),
                    BackgroundColor(background.mix(&Color::BLACK, 0.3)),
                    children![(
                        UiTransform::from_rotation(Rot2::radians(std::f32::consts::FRAC_PI_2)),
                        Text::new(title),
                        Pickable::IGNORE
                    )],
                    Button,
                    observe(
                        |click: On<Pointer<Click>>,
                         mut nodes: Query<(&ChildOf, &mut UiTransform)>,
                         mut toggled: Local<bool>| {
                            let Ok(this) = nodes.get(click.entity) else {
                                return;
                            };
                            let Ok((_, mut transform)) = nodes.get_mut(this.0.0) else {
                                return;
                            };
                            if *toggled {
                                *toggled = false;
                                transform.translation.x = Val::Percent(-100.0);
                            } else {
                                *toggled = true;
                                transform.translation = Val2::ZERO;
                            }
                        }
                    )
                )
            ],
        )
    }

    commands.spawn((
        Node {
            width: percent(20),
            min_width: px(350),
            height: Val::Auto,
            display: Display::Block,
            ..default()
        },
        Pickable::IGNORE,
        children![
            drawer(
                "Properties",
                (
                    Node {
                        padding: UiRect::all(px(4)),
                        display: Display::Grid,
                        grid_template_columns: vec![GridTrack::percent(70.0), GridTrack::auto()],
                        row_gap: px(4),
                        ..default()
                    },
                    children![
                        Text::new("Cursor X:"),
                        PositionXOutMonitor,
                        Text::new("Cursor Y:"),
                        PositionYOutMonitor,
                        Text::new("Total distance:"),
                        DistanceOutMonitor,
                        Text::new("Total goals:"),
                        GoalsOutMonitor,
                        Text::new("Solution found:"),
                        SolvedOutMonitor,
                        Text::new("Time to solve:"),
                        SolutionTimeOutMonitor,
                    ]
                ),
                Color::linear_rgb(0.07, 0.07, 0.07)
            ),
            drawer(
                "Settings",
                (
                    Node {
                        padding: UiRect::all(px(4)),
                        display: Display::Grid,
                        grid_template_columns: vec![GridTrack::percent(70.0), GridTrack::auto()],
                        row_gap: px(4),
                        ..default()
                    },
                    children![
                        Text::new("Goals per frame:"),
                        (
                            slider(
                                SliderProps {
                                    value: 1.0,
                                    min: 1.0,
                                    max: 10.0
                                },
                                (SliderStep(1.0), SliderPrecision(0))
                            ),
                            observe(
                                |on_change: On<ValueChange<f32>>,
                                 mut config: Single<&mut vector::Config>| {
                                    config.goals_per_iteration = on_change.value as usize;
                                }
                            ),
                            observe(slider_self_update)
                        ),
                        Text::new("Path offset:"),
                        (
                            slider(
                                SliderProps {
                                    value: 0.1,
                                    min: 0.01,
                                    max: 5.0
                                },
                                (SliderStep(0.01), SliderPrecision(2))
                            ),
                            observe(
                                |on_change: On<ValueChange<f32>>,
                                 mut config: Single<&mut vector::Config>| {
                                    config.obstacle_offset = on_change.value;
                                }
                            ),
                            observe(slider_self_update),
                        ),
                        Text::new("Center friction:"),
                        (
                            slider(
                                SliderProps {
                                    value: 0.0,
                                    min: 0.0,
                                    max: 1.0
                                },
                                (SliderStep(0.1), SliderPrecision(1))
                            ),
                            observe(
                                |on_change: On<ValueChange<f32>>,
                                 mut config: Single<&mut vector::Config>| {
                                    config.trial_vector_dissipation = on_change.value;
                                }
                            ),
                            observe(slider_self_update),
                        ),
                        Text::new("Show normals:"),
                        (
                            checkbox((), ()),
                            observe(
                                |on_change: On<ValueChange<bool>>,
                                 mut state: ResMut<ShowNormalsInMonitor>| {
                                    state.0 = on_change.value;
                                }
                            ),
                            observe(checkbox_self_update)
                        ),
                    ]
                ),
                Color::linear_rgb(0.07, 0.07, 0.07)
            ),
        ],
    ));
}
