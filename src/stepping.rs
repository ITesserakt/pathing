use bevy::asset::{embedded_asset, load_embedded_asset};
use bevy::prelude::*;
use bevy::ui_widgets::observe;
use bevy::window::RequestRedraw;
use pathing::vector;

pub struct SteppingPlugin;

#[derive(Debug, Resource)]
struct SteppingState {
    running: bool,
    need_to_stop_next_frame: bool,
}

#[derive(Debug, Component)]
struct RunButton;

impl Plugin for SteppingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, build_ui).add_systems(
            First,
            (
                update_step,
                update_run_button.run_if(resource_changed::<SteppingState>),
                update_stepping,
            ),
        );

        embedded_asset!(app, "../assets/icons8-play-32.png");
        embedded_asset!(app, "../assets/icons8-pause-32.png");
        embedded_asset!(app, "../assets/icons8-end-32.png");
    }
}

fn on_run_button_click(
    click: On<Pointer<Click>>,
    mut state: ResMut<SteppingState>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    if click.button != PointerButton::Primary {
        return;
    }
    state.running = !state.running;
    redraw.write(RequestRedraw);
}

fn update_run_button(
    state: Res<SteppingState>,
    buttons: Single<&Children, (With<Button>, With<RunButton>)>,
    mut texts: Query<&mut ImageNode>,
    assets: Res<AssetServer>,
) {
    let play_icon = load_embedded_asset!(&*assets, "../assets/icons8-play-32.png");
    let pause_icon = load_embedded_asset!(&*assets, "../assets/icons8-pause-32.png");

    let children = buttons.into_inner();
    let mut iter = texts.iter_many_mut(children);
    let mut text = iter.fetch_next().unwrap();
    match state.running {
        true => {
            text.image = pause_icon;
        }
        false => {
            text.image = play_icon;
        }
    }
}

fn update_step(mut state: ResMut<SteppingState>) {
    if state.need_to_stop_next_frame {
        state.running = false;
        state.need_to_stop_next_frame = false;
    }
}

fn update_stepping(
    state: Res<SteppingState>,
    solvers: Query<(Entity, &vector::Solution), With<vector::Properties>>,
    mut commands: Commands,
) {
    for (id, solution) in solvers {
        if state.running && matches!(solution, vector::Solution::Disabled) {
            commands.entity(id).insert(vector::Solution::Pending);
        } else if !state.running && matches!(solution, vector::Solution::Pending) {
            commands.entity(id).insert(vector::Solution::Disabled);
        }
    }
}

fn on_step_button_click(
    click: On<Pointer<Click>>,
    mut state: ResMut<SteppingState>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    if click.button != PointerButton::Primary {
        return;
    }
    state.running = true;
    state.need_to_stop_next_frame = true;
    redraw.write(RequestRedraw);
}

fn build_ui(mut commands: Commands, assets: Res<AssetServer>) {
    let play_icon = load_embedded_asset!(&*assets, "../assets/icons8-play-32.png");
    let step_icon = load_embedded_asset!(&*assets, "../assets/icons8-end-32.png");

    fn build_button(icon: Handle<Image>, overrides: impl Bundle) -> impl Bundle {
        (
            Button,
            BorderRadius::all(px(6)),
            Node {
                width: px(32),
                height: px(32),
                ..default()
            },
            overrides,
            children![ImageNode::new(icon).with_color(Color::WHITE)],
        )
    }

    let state = SteppingState {
        running: false,
        need_to_stop_next_frame: false,
    };

    commands.spawn((
        Node {
            width: percent(100),
            height: percent(100),
            ..default()
        },
        Pickable::IGNORE,
        children![(
            Node {
                column_gap: px(4),
                flex_direction: FlexDirection::Row,
                border: UiRect::all(px(2)),
                padding: UiRect::all(px(4)),
                margin: UiRect::all(percent(1))
                    .with_top(Val::Auto)
                    .with_right(Val::Auto),
                ..default()
            },
            Pickable::default(),
            BackgroundColor(Color::linear_rgb(0.07, 0.07, 0.07)),
            BorderRadius::all(px(12)),
            BorderColor::all(Color::WHITE),
            children![
                (
                    build_button(play_icon, RunButton),
                    observe(on_run_button_click)
                ),
                (build_button(step_icon, ()), observe(on_step_button_click))
            ]
        )],
    ));

    commands.insert_resource(state);
}
