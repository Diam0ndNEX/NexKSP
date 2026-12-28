//! NexKSP — M0 app shell.
//!
//! Renders a stand-in Kerbin with an orbit camera. The simulation core lives
//! in `nksp-sim`; this crate only draws and feeds it input.
//!
//! Render scale for M0: 1 world unit = 1 km (planet radius 600 units).
//! From M1 on, rendering uses origin-shifted f64 -> f32 (see PLAN.md §5.2).

use bevy::prelude::*;

const KERBIN_RADIUS_KM: f32 = 600.0;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .add_systems(Startup, setup)
        .add_systems(Update, (spin_planet, orbit_camera))
        .run();
}

#[derive(Component)]
struct Planet;

#[derive(Component)]
struct OrbitCam {
    yaw: f32,
    pitch: f32,
    distance: f32,
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // Planet stand-in — real Kerbin (texture, terrain, atmosphere) comes in M4.
    commands.spawn((
        Planet,
        Mesh3d(meshes.add(Sphere::new(KERBIN_RADIUS_KM).mesh().uv(64, 32))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Srgba::hex("#3b6fd4").unwrap().into(),
            perceptual_roughness: 0.9,
            ..default()
        })),
        Transform::default(),
    ));

    // Sun stand-in.
    commands.spawn((
        DirectionalLight {
            illuminance: 4_000.0,
            ..default()
        },
        Transform::from_xyz(5_000.0, 2_000.0, 3_000.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    // Camera.
    commands.spawn((
        Camera3d::default(),
        OrbitCam {
            yaw: 0.6,
            pitch: 0.35,
            distance: 2_500.0,
        },
        Transform::default(),
    ));

    // HUD.
    commands.spawn((
        Text::new("NexKSP — M0 scaffold\nA/D yaw · W/S pitch · Q/E zoom"),
        TextFont {
            font_size: FontSize::Px(20.0),
            ..default()
        },
        Node {
            position_type: PositionType::Absolute,
            left: px(16.0),
            top: px(16.0),
            ..default()
        },
    ));
}

fn spin_planet(time: Res<Time>, mut q: Query<&mut Transform, With<Planet>>) {
    for mut t in &mut q {
        // Kerbin's real 6 h day would be a blur; slow it for looks.
        t.rotate_y(time.delta_secs() * 0.02);
    }
}

fn orbit_camera(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut q: Query<(&mut OrbitCam, &mut Transform)>,
) {
    let dt = time.delta_secs();
    for (mut cam, mut transform) in &mut q {
        if keys.pressed(KeyCode::KeyA) {
            cam.yaw -= 1.2 * dt;
        }
        if keys.pressed(KeyCode::KeyD) {
            cam.yaw += 1.2 * dt;
        }
        if keys.pressed(KeyCode::KeyW) {
            cam.pitch += 0.9 * dt;
        }
        if keys.pressed(KeyCode::KeyS) {
            cam.pitch -= 0.9 * dt;
        }
        cam.pitch = cam.pitch.clamp(-1.4, 1.4);
        if keys.pressed(KeyCode::KeyQ) {
            cam.distance *= 1.0 + dt;
        }
        if keys.pressed(KeyCode::KeyE) {
            cam.distance = (cam.distance * (1.0 - dt)).max(700.0);
        }
        cam.distance = cam.distance.clamp(700.0, 20_000.0);

        transform.translation = Vec3::new(
            cam.distance * cam.pitch.cos() * cam.yaw.sin(),
            cam.distance * cam.pitch.sin(),
            cam.distance * cam.pitch.cos() * cam.yaw.cos(),
        );
        transform.look_at(Vec3::ZERO, Vec3::Y);
    }
}