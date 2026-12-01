use godot::classes::{
    input::MouseMode, BoxShape3D, Camera3D, CharacterBody3D, CollisionShape3D, ColorRect,
    ICharacterBody3D, Input, InputEvent, InputEventMouseMotion, Node3D,
    PhysicsRayQueryParameters3D, RayCast3D, Engine, AudioServer, ShaderMaterial, PhysicsServer3D, RigidBody3D,
};
use godot::obj::WithBaseField;
use godot::prelude::*;

use crate::fx::Dust;
use crate::gun::Gun;
use crate::traverse::{self, Kind as TraverseKind, Pose, Traverse};
use crate::helpers::{damp, damp_v3, f32_lerp, smoothstep, spring_step, vec3_lerp};

/// First-person controller with Bodycam-style free aim:
/// the crosshair moves inside a soft deadzone, the view always turns a little,
/// and turns more the closer the crosshair gets to the deadzone edge.
/// The view itself follows a damped spring, which gives turns momentum.
#[derive(GodotClass)]
#[class(base=CharacterBody3D)]
struct Player {
    base: Base<CharacterBody3D>,

    // ── movement ────────────────────────────────────────────────
    #[export]
    speed: f32,
    #[export]
    sprint_speed: f32,
    #[export]
    crouch_speed: f32,
    #[export]
    ground_accel: f32,
    #[export]
    ground_decel: f32,
    #[export]
    air_control: f32,
    #[export]
    jump: f32,
    #[export]
    gravity: f32,

    // ── crouch ──────────────────────────────────────────────────
    #[export]
    crouch_height_scale: f32,
    #[export]
    crouch_transition: f32,
    #[export]
    crouch_toggle_mode: bool,
    #[export]
    is_crouching: bool,
    crouch_scale: f32,
    stand_height: f32,
    shape_bottom: f32,

    // ── look / free aim ─────────────────────────────────────────
    /// Degrees of turn per pixel of mouse movement.
    #[export]
    mouse_sensitivity: f32,
    /// Half-size of the free-aim zone, in degrees (x = horizontal, y = vertical).
    #[export]
    deadzone_degrees: Vector2,
    /// Share of mouse movement that turns the view while the crosshair is at the centre.
    #[export]
    deadzone_inner_turn: f32,
    /// How far out (0..1 of the zone) the turn share starts ramping up to 100%.
    #[export]
    deadzone_ramp_start: f32,
    /// Spring stiffness of the view following the mouse. Lower = heavier.
    #[export]
    look_stiffness: f32,
    /// < 1 overshoots slightly (momentum), 1 = no overshoot.
    #[export]
    look_damping: f32,
    #[export]
    max_pitch_degrees: f32,

    target_yaw: f32,
    target_pitch: f32,
    look_yaw: f32,
    look_pitch: f32,
    look_yaw_vel: f32,
    look_pitch_vel: f32,
    /// Crosshair offset from view centre, degrees. x right, y down.
    aim_offset: Vector2,

    // ── camera feel ─────────────────────────────────────────────
    #[export]
    fov: f32,
    #[export]
    ads_fov: f32,
    #[export]
    ads_speed: f32,
    /// Deadzone multiplier while aiming down sights.
    #[export]
    ads_deadzone_scale: f32,
    ads_t: f32,

    #[export]
    bob_amount: f32,
    #[export]
    bob_frequency: f32,
    bob_time: f32,
    bob_offset: Vector3,

    #[export]
    strafe_roll_degrees: f32,
    #[export]
    turn_roll: f32,
    roll: f32,
    roll_vel: f32,

    #[export]
    lean_distance: f32,
    #[export]
    lean_roll_degrees: f32,
    #[export]
    lean_speed: f32,
    lean: f32,

    // ── shooting ────────────────────────────────────────────────
    #[export]
    fire_cooldown: f32,
    /// World speed while bullet time is on (V).
    #[export]
    bullet_time_scale: f32,
    bullet_time: bool,
    /// Instant upward view velocity per shot (deg/s), recovered by the look spring.
    #[export]
    recoil_kick: f32,
    /// Sideways randomness of the kick (fraction of recoil_kick).
    #[export]
    recoil_yaw_spread: f32,
    /// Part of the kick that does not recover (degrees of pitch per shot).
    #[export]
    recoil_persist: f32,
    /// How far the crosshair jumps up inside the deadzone per shot (degrees).
    #[export]
    recoil_aim_kick: f32,
    #[export]
    recoil_roll_kick: f32,
    fire_timer: f32,
    /// The click that re-captures the mouse shouldn't also fire.
    swallow_shot: bool,

    // ── shot feel ───────────────────────────────────────────────
    /// Camera shake per shot (0..1 trauma; shake grows with its square).
    #[export]
    shake_per_shot: f32,

    // ── doors & loose props ──
    /// How hard walking shoves a door / prop (kg of "push"; higher = it gives way faster).
    #[export]
    door_push_mass: f32,
    /// Horizontal speed (m/s) at which you slam through instead of pushing.
    #[export]
    door_slam_speed: f32,
    #[export]
    door_slam_mass: f32,
    /// Fraction of your speed you keep when slamming through.
    #[export]
    door_slam_keep: f32,
    #[export]
    door_slam_shake: f32,
    #[export]
    shake_max_degrees: f32,
    /// FOV kick per shot (degrees).
    #[export]
    fov_punch: f32,
    /// How far the arms snap back on a shot (1 = full hands_kick_back / degrees).
    #[export]
    hands_kick_impulse: f32,
    /// Arm snap-back distance (m) and muzzle climb (degrees) at full kick.
    #[export]
    hands_kick_back: f32,
    #[export]
    hands_kick_degrees: f32,
    /// Recoil the arms are actively fighting off (fast) and the residual they ease out of (slow).
    hands_kick: f32,
    hands_kick_slow: f32,
    /// Reaction time: the arms absorb the hit for a moment before they push back.
    hands_kick_hold: f32,
    /// Which way this shot twisted the gun (-1..1); the wrists correct it with the rest.
    hands_kick_side: f32,
    /// Small held-and-snapped muscle corrections while recovering (not a wobble).
    hands_twitch: Vector3,
    hands_twitch_target: Vector3,
    hands_twitch_clock: f32,
    /// Kick still to be fed in: the snap is spread over a frame or two, not a teleport.
    hands_kick_pending: f32,
    hands_rest: Option<Vector3>,
    /// Camera pitch per m/s² of forward acceleration: the head lags when you start, pitches when you stop.
    #[export]
    momentum_lean: f32,
    /// Head dip per m/s of landing speed.
    #[export]
    landing_dip: f32,
    prev_velocity: Vector3,
    momentum_pitch: f32,
    momentum_pitch_vel: f32,
    momentum_roll: f32,
    momentum_roll_vel: f32,
    land_offset: f32,
    land_vel: f32,
    was_on_floor: bool,
    trauma: f32,
    fov_kick: f32,
    pulse: f32,
    shake_time: f32,
    post: Option<Gd<ShaderMaterial>>,
    dust: Option<Gd<Dust>>,

    // ── crosshair / hands ───────────────────────────────────────
    #[export]
    crosshair_visible: bool,
    #[export]
    hands_horizontal_sway: f32,
    #[export]
    hands_vertical_sway: f32,
    #[export]
    hands_turn_lag: f32,
    #[export]
    raycast_distance: f32,
    /// How far ahead (m) a wall must be for the off hand to reach out and touch it.
    #[export(range = (0.2, 0.8, 0.01))]
    wall_reach: f32,
    /// How much the planted hand's wrist tips back toward the shoulder (0 flat .. 1 fingertips only).
    #[export(range = (0.0, 1.0, 0.01))]
    wall_wrist_tilt: f32,
    crosshair_world_pos: Vector3,
    crosshair_offset: Vector2,

    // ── climb / reach ───────────────────────────────────────────
    /// Vault / mantle / climb in progress, and what it wants this frame.
    trav: Option<Traverse>,
    trav_pose: Pose,
    trav_exit_speed: f32,
    /// Seconds left in which a jump press still turns into a vault/climb.
    ledge_buffer: f32,
    gun_drop: f32,
    wall_lerp_t: f32,
    /// 0 standing still .. ~1.6 sprinting, on the floor (drives the arm swing).
    walk_amt: f32,
    idle_time: f32,
    lh_open: Option<Gd<Node3D>>,
    lh_relaxed: Option<Gd<Node3D>>,
    lh_support: Option<Gd<Node3D>>,
    lh_anchor: Option<Gd<Node3D>>,
    lh_wall: Transform3D,

    // ── nodes ───────────────────────────────────────────────────
    head: Option<Gd<Node3D>>,
    head_base_pos: Vector3,
    camera: Option<Gd<Camera3D>>,
    hands: Option<Gd<Node3D>>,
    gun: Option<Gd<Gun>>,
    lefthand: Option<Gd<Node3D>>,
    lefthand_base: Option<Gd<Node3D>>,
    player_collision: Option<Gd<CollisionShape3D>>,
    collision_box: Option<Gd<BoxShape3D>>,
    crosshair_node: Option<Gd<ColorRect>>,
    reach_ray: Option<Gd<RayCast3D>>,
}

#[godot_api]
impl ICharacterBody3D for Player {
    fn init(base: Base<CharacterBody3D>) -> Self {
        Self {
            base,

            speed: 2.0,
            sprint_speed: 4.2,
            crouch_speed: 1.2,
            ground_accel: 7.0,
            ground_decel: 9.0,
            air_control: 0.25,
            jump: 5.0,
            gravity: 20.0,

            crouch_height_scale: 0.6,
            crouch_transition: 10.0,
            crouch_toggle_mode: true,
            is_crouching: false,
            crouch_scale: 1.0,
            stand_height: 2.0,
            shape_bottom: 0.0,

            mouse_sensitivity: 0.07,
            deadzone_degrees: Vector2::new(12.0, 8.0),
            deadzone_inner_turn: 0.12,
            deadzone_ramp_start: 0.35,
            look_stiffness: 140.0,
            look_damping: 0.72,
            max_pitch_degrees: 85.0,

            target_yaw: 0.0,
            target_pitch: 0.0,
            look_yaw: 0.0,
            look_pitch: 0.0,
            look_yaw_vel: 0.0,
            look_pitch_vel: 0.0,
            aim_offset: Vector2::ZERO,

            fov: 90.0,
            ads_fov: 65.0,
            ads_speed: 10.0,
            ads_deadzone_scale: 0.3,
            ads_t: 0.0,

            bob_amount: 0.05,
            bob_frequency: 2.3,
            bob_time: 0.0,
            bob_offset: Vector3::ZERO,

            strafe_roll_degrees: 1.5,
            turn_roll: 0.012,
            roll: 0.0,
            roll_vel: 0.0,

            lean_distance: 0.35,
            lean_roll_degrees: 9.0,
            lean_speed: 8.0,
            lean: 0.0,

            fire_cooldown: 0.18,
            bullet_time_scale: 0.25,
            bullet_time: false,
            recoil_kick: 340.0,
            recoil_yaw_spread: 0.3,
            recoil_persist: 1.2,
            recoil_aim_kick: 3.0,
            recoil_roll_kick: 110.0,
            fire_timer: 0.0,
            swallow_shot: false,

            shake_per_shot: 0.85,
            door_push_mass: 14.0,
            door_slam_speed: 3.4,
            door_slam_mass: 65.0,
            door_slam_keep: 0.85,
            door_slam_shake: 0.25,
            shake_max_degrees: 3.5,
            fov_punch: 9.0,
            hands_kick_impulse: 0.85,
            hands_kick_back: 0.24,
            hands_kick_degrees: 55.0,
            hands_kick: 0.0,
            hands_kick_slow: 0.0,
            hands_kick_hold: 0.0,
            hands_kick_side: 0.0,
            hands_twitch: Vector3::ZERO,
            hands_twitch_target: Vector3::ZERO,
            hands_twitch_clock: 0.0,
            hands_kick_pending: 0.0,
            hands_rest: None,
            momentum_lean: 0.35,
            landing_dip: 0.035,
            prev_velocity: Vector3::ZERO,
            momentum_pitch: 0.0,
            momentum_pitch_vel: 0.0,
            momentum_roll: 0.0,
            momentum_roll_vel: 0.0,
            land_offset: 0.0,
            land_vel: 0.0,
            was_on_floor: true,
            trauma: 0.0,
            fov_kick: 0.0,
            pulse: 0.0,
            shake_time: 0.0,
            post: None,
            dust: None,

            crosshair_visible: true,
            hands_horizontal_sway: 0.2,
            hands_vertical_sway: 0.1,
            hands_turn_lag: 0.0006,
            raycast_distance: 200.0,
            wall_reach: 0.4,
            wall_wrist_tilt: 0.45,
            crosshair_world_pos: Vector3::ZERO,
            crosshair_offset: Vector2::ZERO,

            trav: None,
            trav_pose: Pose::default(),
            trav_exit_speed: 0.0,
            ledge_buffer: 0.0,
            gun_drop: 0.0,
            wall_lerp_t: 0.0,
            walk_amt: 0.0,
            idle_time: 0.0,
            lh_open: None,
            lh_relaxed: None,
            lh_support: None,
            lh_anchor: None,
            lh_wall: Transform3D::IDENTITY,

            head: None,
            head_base_pos: Vector3::ZERO,
            camera: None,
            hands: None,
            gun: None,
            lefthand: None,
            lefthand_base: None,
            player_collision: None,
            collision_box: None,
            crosshair_node: None,
            reach_ray: None,
        }
    }

    fn ready(&mut self) {
        Input::singleton().set_mouse_mode(MouseMode::CAPTURED);
        crate::dev::register(&mut self.to_gd().upcast(), None, &[]);

        let head = self.base().get_node_as::<Node3D>("Head");
        self.head_base_pos = head.get_position();
        self.head = Some(head);
        self.camera = Some(self.base().get_node_as::<Camera3D>("Head/Camera"));
        self.hands = Some(self.base().get_node_as::<Node3D>("Head/Hands"));
        self.gun = self
            .base()
            .try_get_node_as::<Gun>("Head/Hands/RightHand/Gun");
        self.lefthand = self.base().try_get_node_as::<Node3D>("Head/LeftHand");
        self.lefthand_base = self.base().try_get_node_as::<Node3D>("Head/LeftHandBase");
        if let Some(lh) = self.lefthand.as_ref() {
            let find = |name: &str| {
                lh.find_child_ex(name)
                    .owned(false)
                    .done()
                    .and_then(|n| n.try_cast::<Node3D>().ok())
            };
            self.lh_open = find("Open");
            self.lh_relaxed = find("Relaxed");
            crate::viewmodel::stylize(&lh.clone().upcast());
        }
        if let Some(hands) = self.hands.as_ref() {
            crate::viewmodel::stylize(&hands.clone().upcast());
            let find = |name: &str| {
                hands
                    .find_child_ex(name)
                    .owned(false)
                    .done()
                    .and_then(|n| n.try_cast::<Node3D>().ok())
            };
            self.lh_support = find("Support");
            self.lh_anchor = find("SupportAnchor");
        }
        self.reach_ray = Some(self.base().get_node_as::<RayCast3D>("ReachRay"));

        // Crouch resizes the box instead of scaling the node (Jolt dislikes scaled shapes).
        let collision = self
            .base()
            .get_node_as::<CollisionShape3D>("CollisionShape3D");
        if let Some(shape) = collision.get_shape() {
            if let Ok(shape) = shape.try_cast::<BoxShape3D>() {
                self.stand_height = shape.get_size().y;
                self.shape_bottom = collision.get_position().y - self.stand_height / 2.0;
                self.collision_box = Some(shape);
            }
        }
        self.player_collision = Some(collision);

        let crosshair = self
            .base()
            .get_node_as::<ColorRect>("CrosshairLayer/CrosshairDot");
        self.crosshair_offset = crosshair.get_size() / 2.0;
        self.crosshair_node = Some(crosshair);

        self.target_yaw = self.base().get_rotation_degrees().y;

        // Screen-space post (lens flares, aberration, grain) lives in the player scene.
        if let Some(rect) = self.base().try_get_node_as::<ColorRect>("PostLayer/Post") {
            self.post = rect
                .get_material()
                .and_then(|m| m.try_cast::<ShaderMaterial>().ok());
        }

        // Every level gets a dust system, even if the level author forgot one.
        let mut tree = self.base().get_tree().unwrap();
        if tree.get_first_node_in_group(crate::fx::GROUP).is_none() {
            if let Some(mut scene) = tree.get_current_scene() {
                let mut dust = Dust::new_alloc();
                dust.set_name("Dust");
                scene.call_deferred("add_child", &[dust.to_variant()]);
            }
        }
        self.look_yaw = self.target_yaw;
    }

    fn input(&mut self, event: Gd<InputEvent>) {
        let mut input = Input::singleton();
        let captured = input.get_mouse_mode() == MouseMode::CAPTURED;

        if event.is_action_pressed("ui_cancel") {
            input.set_mouse_mode(if captured {
                MouseMode::VISIBLE
            } else {
                MouseMode::CAPTURED
            });
            return;
        }
        if !captured {
            if event.is_action_pressed("shoot") {
                input.set_mouse_mode(MouseMode::CAPTURED);
                self.swallow_shot = true;
            }
            return;
        }

        if let Ok(motion) = event.try_cast::<InputEventMouseMotion>() {
            // Applied immediately so the crosshair responds this frame;
            // the view catches up through the spring in physics_process.
            let delta_deg = motion.get_relative() * self.mouse_sensitivity;
            self.apply_look_delta(delta_deg);
        }
    }

    fn process(&mut self, _delta: f64) {
        self.update_crosshair();
        if self.dust.is_none() {
            self.dust = Dust::find(&self.base().clone().upcast());
        }
        let haze = self.dust.as_ref().map(|d| d.bind().haze()).unwrap_or(0.0);
        let pulse = self.pulse;
        if let Some(post) = self.post.as_mut() {
            post.set_shader_parameter("pulse", &pulse.to_variant());
            post.set_shader_parameter("haze", &haze.to_variant());
        }
    }

    fn physics_process(&mut self, delta: f64) {
        let dt = delta as f32;
        let input = Input::singleton();

        // Bullet time slows the world (dt is scaled); aim and camera feel run on real time.
        if input.is_action_just_pressed("bullet_time") {
            self.set_bullet_time(!self.bullet_time);
        }
        let time_scale = Engine::singleton().get_time_scale() as f32;
        let real_dt = if time_scale > 0.0 { dt / time_scale } else { dt };

        // ── ADS ────────────────────────────────────────────────
        let ads_target = if input.is_action_pressed("ads") { 1.0 } else { 0.0 };
        self.ads_t = damp(self.ads_t, ads_target, self.ads_speed, real_dt);
        // shot feel decays in real time, even in bullet time
        self.trauma = (self.trauma - real_dt * 1.8).max(0.0);
        self.fov_kick *= (-10.0 * real_dt).exp();
        self.pulse *= (-9.0 * real_dt).exp();
        self.shake_time += real_dt;
        let fov = f32_lerp(self.fov, self.ads_fov, self.ads_t) + self.fov_kick;
        if let Some(camera) = self.camera.as_mut() {
            camera.set_fov(fov);
        }
        // Shrinking zone pushes overflow into the view, so the aim point stays put.
        self.push_aim_overflow_into_view();

        // ── look spring ───────────────────────────────────────
        spring_step(
            &mut self.look_yaw,
            &mut self.look_yaw_vel,
            self.target_yaw,
            self.look_stiffness,
            self.look_damping,
            real_dt,
        );
        spring_step(
            &mut self.look_pitch,
            &mut self.look_pitch_vel,
            self.target_pitch,
            self.look_stiffness,
            self.look_damping,
            real_dt,
        );
        self.look_pitch = self
            .look_pitch
            .clamp(-self.max_pitch_degrees - 5.0, self.max_pitch_degrees + 5.0);

        let yaw = self.look_yaw;
        self.base_mut()
            .set_rotation(Vector3::new(0.0, yaw.to_radians(), 0.0));

        // ── movement ──────────────────────────────────────────
        let velocity = if self.trav.is_some() {
            Vector3::ZERO
        } else {
            self.update_movement(dt)
        };
        let velocity = self.update_traverse(dt, velocity);
        self.update_crouch(dt);
        self.update_head(dt, real_dt, velocity);

        // ── aim ray, hands, shooting ──────────────────────────
        self.update_aim_point();
        self.update_hands(real_dt);

        self.fire_timer = (self.fire_timer - dt).max(0.0);
        if input.is_action_just_pressed("reload") {
            if let Some(gun) = self.gun.as_mut() {
                gun.bind_mut().reload();
            }
        }
        if input.is_action_just_pressed("shoot") {
            if self.swallow_shot {
                self.swallow_shot = false;
            } else if self.fire_timer <= 0.0 {
                self.fire();
            }
        }

        // ── climbing / reach ──────────────────────────────────
        self.update_left_hand(dt, real_dt);

        self.base_mut().set_velocity(velocity);
        self.base_mut().move_and_slide();
        if self.trav.is_none() {
            self.push_bodies(velocity);
        }
    }
}

#[godot_api]
impl Player {
    /// Debug: "kind t" of the vault/climb in progress, or "" when none.
    #[func]
    fn traverse_state(&self) -> GString {
        match self.trav.as_ref() {
            Some(t) => format!("{:?} {:.3} h={:.2}", t.kind, t.t, t.height).as_str().into(),
            None => GString::new(),
        }
    }
}

impl Player {
    fn deadzone(&self) -> Vector2 {
        self.deadzone_degrees * f32_lerp(1.0, self.ads_deadzone_scale, self.ads_t)
    }

    /// Split one axis of mouse movement between crosshair travel and view turn.
    fn split_axis(&self, offset: f32, delta: f32, max: f32) -> (f32, f32) {
        if max <= 0.0001 {
            return (0.0, delta);
        }
        let outward = delta * offset >= 0.0;
        let n = (offset.abs() / max).clamp(0.0, 1.0);
        let turn_share = if outward {
            f32_lerp(
                self.deadzone_inner_turn,
                1.0,
                smoothstep(self.deadzone_ramp_start, 1.0, n),
            )
        } else {
            self.deadzone_inner_turn
        };

        let mut new_offset = offset + delta * (1.0 - turn_share);
        let mut view = delta * turn_share;
        if new_offset.abs() > max {
            let over = new_offset - new_offset.signum() * max;
            new_offset -= over;
            view += over;
        }
        (new_offset, view)
    }

    fn apply_look_delta(&mut self, delta_deg: Vector2) {
        let max = self.deadzone();
        let (ox, vx) = self.split_axis(self.aim_offset.x, delta_deg.x, max.x);
        let (oy, vy) = self.split_axis(self.aim_offset.y, delta_deg.y, max.y);
        self.aim_offset = Vector2::new(ox, oy);
        self.add_view_turn(Vector2::new(vx, vy));
    }

    /// x = right, y = down, in degrees.
    fn add_view_turn(&mut self, turn: Vector2) {
        self.target_yaw -= turn.x;
        self.target_pitch = (self.target_pitch - turn.y)
            .clamp(-self.max_pitch_degrees, self.max_pitch_degrees);
    }

    fn push_aim_overflow_into_view(&mut self) {
        let max = self.deadzone();
        let clamped = Vector2::new(
            self.aim_offset.x.clamp(-max.x, max.x),
            self.aim_offset.y.clamp(-max.y, max.y),
        );
        let over = self.aim_offset - clamped;
        if over != Vector2::ZERO {
            self.aim_offset = clamped;
            self.add_view_turn(over);
        }
    }

    /// Aim direction in camera space.
    fn aim_local_dir(&self) -> Vector3 {
        Basis::from_euler(
            EulerOrder::YXZ,
            Vector3::new(
                -self.aim_offset.y.to_radians(),
                -self.aim_offset.x.to_radians(),
                0.0,
            ),
        ) * Vector3::FORWARD
    }

    fn aim_ray(&self) -> Option<(Vector3, Vector3)> {
        let camera = self.camera.as_ref()?;
        let t = camera.get_global_transform();
        Some((t.origin, (t.basis * self.aim_local_dir()).normalized()))
    }

    fn update_crosshair(&mut self) {
        let Some(camera) = self.camera.as_ref() else {
            return;
        };
        let viewport_size = self.base().get_viewport().unwrap().get_visible_rect().size;
        let half = viewport_size / 2.0;
        // Camera keeps height by default → fov is vertical.
        let tan_half_fov = (camera.get_fov().to_radians() / 2.0).tan();
        let ax = self.aim_offset.x.to_radians();
        let ay = self.aim_offset.y.to_radians();
        let screen = half
            + Vector2::new(
                ax.tan() / tan_half_fov * half.y,
                ay.tan() / ax.cos() / tan_half_fov * half.y,
            );

        let visible = self.crosshair_visible;
        let offset = self.crosshair_offset;
        if let Some(crosshair) = self.crosshair_node.as_mut() {
            crosshair.set_visible(visible);
            crosshair.set_position(screen - offset);
        }
    }

    fn raycast(&mut self, from: Vector3, to: Vector3) -> Option<(Vector3, Gd<Object>)> {
        let mut exclude = Array::new();
        exclude.push(self.base().get_rid());
        let mut query = PhysicsRayQueryParameters3D::create(from, to)?;
        query.set_exclude(&exclude);
        let mut space = self.base().get_world_3d()?.get_direct_space_state()?;
        let result = space.intersect_ray(&query);
        let pos = result.get("position")?.try_to::<Vector3>().ok()?;
        let collider = result.get("collider")?.try_to::<Gd<Object>>().ok()?;
        Some((pos, collider))
    }

    fn update_aim_point(&mut self) {
        let Some((origin, dir)) = self.aim_ray() else {
            return;
        };
        let end = origin + dir * self.raycast_distance;
        self.crosshair_world_pos = match self.raycast(origin, end) {
            Some((pos, _)) => pos,
            None => end,
        };
    }

    fn fire(&mut self) {
        if self.gun_drop > 0.3 {
            return;
        }
        self.fire_timer = self.fire_cooldown;

        let Some((origin, dir)) = self.aim_ray() else {
            return;
        };
        let target = self.crosshair_world_pos;
        let shooter = self.base().get_rid();
        let fired = match self.gun.as_mut() {
            Some(gun) => gun.bind_mut().fire(target, dir, origin, shooter),
            None => false,
        };
        if !fired {
            return;
        }

        // Recoil: the view gets a velocity kick that the look spring recovers,
        // plus a small permanent climb; the crosshair jumps inside the zone.
        let ads_damp = f32_lerp(1.0, 0.6, self.ads_t);
        let kick = self.recoil_kick * ads_damp;
        self.look_pitch_vel += kick * godot::global::randf_range(0.85, 1.15) as f32;
        self.look_yaw_vel += kick
            * self.recoil_yaw_spread
            * godot::global::randf_range(-1.0, 1.0) as f32;
        self.target_pitch = (self.target_pitch + self.recoil_persist * ads_damp)
            .clamp(-self.max_pitch_degrees, self.max_pitch_degrees);
        self.aim_offset.y -= self.recoil_aim_kick * ads_damp;
        self.aim_offset.x +=
            self.recoil_aim_kick * 0.3 * godot::global::randf_range(-1.0, 1.0) as f32;
        self.roll_vel += self.recoil_roll_kick * godot::global::randf_range(-1.0, 1.0) as f32;
        self.trauma = (self.trauma + self.shake_per_shot).min(1.0);
        self.hands_kick_pending += self.hands_kick_impulse * f32_lerp(1.0, 0.7, self.ads_t);
        self.hands_kick_hold = 0.045;
        self.hands_kick_side = godot::global::randf_range(-1.0, 1.0) as f32;
        self.fov_kick += self.fov_punch * ads_damp;
        self.pulse = 1.0;
        self.push_aim_overflow_into_view();
    }

    fn set_bullet_time(&mut self, on: bool) {
        self.bullet_time = on;
        let scale = if on {
            self.bullet_time_scale.clamp(0.05, 1.0)
        } else {
            1.0
        };
        // Physics still ticks at the same real-time rate, just with a smaller delta.
        Engine::singleton().set_time_scale(scale as f64);
        // sound slows down with the world
        AudioServer::singleton().set_playback_speed_scale(scale);
    }

    fn update_movement(&mut self, dt: f32) -> Vector3 {
        let input = Input::singleton();
        let input_dir = input.get_vector("move_left", "move_right", "move_forward", "move_back");
        let basis = self.base().get_global_transform().basis;
        let direction = basis * Vector3::new(input_dir.x, 0.0, input_dir.y);
        let on_floor = self.base().is_on_floor();
        let mut velocity = self.base().get_velocity();

        // Jump toward something climbable → vault / mantle / climb instead.
        // In the air, a recent press (or holding jump) grabs ledges as you reach them.
        let jump_pressed = input.is_action_just_pressed("jump");
        if jump_pressed {
            self.ledge_buffer = 0.45;
        } else {
            self.ledge_buffer = (self.ledge_buffer - dt).max(0.0);
        }
        // Any direction works: forward for everything, backwards / sideways only
        // for low stuff (hop up onto it or over it without looking).
        let wants_over = input_dir.length() > 0.2
            && (self.ledge_buffer > 0.0 || (!on_floor && input.is_action_pressed("jump")));
        if wants_over && self.try_traverse(velocity, direction, on_floor) {
            return Vector3::ZERO;
        }
        if on_floor {
            if jump_pressed {
                velocity.y = self.jump;
            }
        } else {
            velocity.y -= self.gravity * dt;
        }

        let sprinting = input.is_action_pressed("sprint")
            && !self.is_crouching
            && self.ads_t < 0.5
            && input_dir.y < -0.1;
        let max_speed = if self.is_crouching {
            self.crouch_speed
        } else if sprinting {
            self.sprint_speed
        } else {
            self.speed
        };

        let target = direction * max_speed;
        let mut horizontal = Vector3::new(velocity.x, 0.0, velocity.z);
        let rate = if input_dir != Vector2::ZERO {
            self.ground_accel
        } else {
            self.ground_decel
        };
        let control = if on_floor { 1.0 } else { self.air_control };
        horizontal = horizontal.move_toward(target, rate * control * dt);
        velocity.x = horizontal.x;
        velocity.z = horizontal.z;
        velocity
    }

    fn update_crouch(&mut self, dt: f32) {
        let input = Input::singleton();
        let wants_crouch = if self.crouch_toggle_mode {
            if input.is_action_just_pressed("crouch") {
                !self.is_crouching
            } else {
                self.is_crouching
            }
        } else {
            input.is_action_pressed("crouch")
        };

        // Don't stand up into a ceiling.
        if self.is_crouching && !wants_crouch {
            let origin = self.base().get_global_position();
            let from = origin + Vector3::UP * (self.shape_bottom + 0.1);
            let to = origin + Vector3::UP * (self.shape_bottom + self.stand_height + 0.05);
            if self.raycast(from, to).is_none() {
                self.is_crouching = false;
            }
        } else {
            self.is_crouching = wants_crouch;
        }

        let target = if self.is_crouching {
            self.crouch_height_scale
        } else {
            1.0
        };
        self.crouch_scale = damp(self.crouch_scale, target, self.crouch_transition, dt);

        let height = self.stand_height * self.crouch_scale;
        let bottom = self.shape_bottom;
        if let Some(shape) = self.collision_box.as_mut() {
            let mut size = shape.get_size();
            size.y = height;
            shape.set_size(size);
        }
        if let Some(collision) = self.player_collision.as_mut() {
            let mut pos = collision.get_position();
            pos.y = bottom + height / 2.0;
            collision.set_position(pos);
        }
    }

    fn update_head(&mut self, dt: f32, real_dt: f32, velocity: Vector3) {
        let input = Input::singleton();
        let on_floor = self.base().is_on_floor();
        let basis = self.base().get_global_transform().basis;
        let local_vel = basis.transposed() * velocity;
        let speed = Vector3::new(velocity.x, 0.0, velocity.z).length();

        // Bob: vertical once per step, horizontal once per two steps (figure-8).
        let bob_target = if on_floor && speed > 0.3 {
            self.bob_time += dt * speed * self.bob_frequency;
            let scale = (speed / self.speed).min(1.6) * f32_lerp(1.0, 0.3, self.ads_t);
            Vector3::new(
                (self.bob_time * 0.5).sin() * self.bob_amount * 0.6,
                -self.bob_time.sin().abs() * self.bob_amount,
                0.0,
            ) * scale
        } else {
            Vector3::ZERO
        };
        self.bob_offset = damp_v3(self.bob_offset, bob_target, 12.0, dt);
        let walk_target = if on_floor { (speed / self.speed).min(1.6) } else { 0.0 };
        self.walk_amt = damp(self.walk_amt, walk_target, 8.0, dt);
        self.idle_time += real_dt;

        // Lean (Q/E).
        let lean_input = input.get_action_strength("lean_right") - input.get_action_strength("lean_left");
        self.lean = damp(self.lean, lean_input, self.lean_speed, real_dt);

        // Weight: the head lags behind acceleration and dips on landing (both on springs).
        let accel = if dt > 0.0 {
            basis.transposed() * ((velocity - self.prev_velocity) / dt)
        } else {
            Vector3::ZERO
        };
        if on_floor && !self.was_on_floor {
            self.land_vel -= (-self.prev_velocity.y).max(0.0) * self.landing_dip * 12.0;
        }
        self.was_on_floor = on_floor;
        self.prev_velocity = velocity;
        // forward accel (local -Z) pitches the view back; braking pitches it forward
        let pitch_target = (-accel.z * self.momentum_lean).clamp(-4.0, 4.0);
        let roll_target_m = (accel.x * self.momentum_lean * 0.6).clamp(-3.0, 3.0);
        spring_step(&mut self.momentum_pitch, &mut self.momentum_pitch_vel, pitch_target, 40.0, 0.55, real_dt);
        spring_step(&mut self.momentum_roll, &mut self.momentum_roll_vel, roll_target_m, 40.0, 0.55, real_dt);
        spring_step(&mut self.land_offset, &mut self.land_vel, 0.0, 120.0, 0.5, dt);

        let crouch_drop = self.stand_height * (1.0 - self.crouch_scale);
        let head_pos = self.trav_pose.head
            + self.head_base_pos
            + Vector3::new(0.0, self.land_offset, 0.0)
            + self.bob_offset
            + Vector3::new(
                self.lean * self.lean_distance,
                -crouch_drop - self.lean.abs() * 0.06,
                0.0,
            );

        let pitch = self.look_pitch;
        if let Some(head) = self.head.as_mut() {
            head.set_position(head_pos);
            head.set_rotation(Vector3::new(pitch.to_radians(), 0.0, 0.0));
        }

        // Roll: into strafes, into turns, with lean, plus shot impulses on the spring.
        let roll_target = -local_vel.x / self.sprint_speed.max(0.1) * self.strafe_roll_degrees
            + self.look_yaw_vel * self.turn_roll
            - self.lean * self.lean_roll_degrees;
        spring_step(&mut self.roll, &mut self.roll_vel, roll_target, 90.0, 0.6, real_dt);
        let roll = self.roll;
        // Trauma shake: smooth pseudo-noise, strength ∝ trauma².
        let t = self.shake_time;
        let amount = self.trauma * self.trauma * self.shake_max_degrees;
        let sx = ((t * 31.0).sin() + (t * 17.3 + 1.7).sin() * 0.6) * 0.6 * amount;
        let sy = ((t * 27.0 + 4.1).sin() + (t * 13.7).sin() * 0.6) * 0.6 * amount;
        let sz = (t * 23.0 + 2.3).sin() * 0.8 * amount;
        // weighty sway: the shoulders rock with each step
        let step_roll = if on_floor && speed > 0.3 {
            (self.bob_time * 0.5).sin() * 0.9 * (speed / self.speed).min(1.6) * f32_lerp(1.0, 0.3, self.ads_t)
        } else {
            0.0
        };
        let (mp, mr) = (
            self.momentum_pitch + self.trav_pose.cam_pitch,
            self.momentum_roll + self.trav_pose.cam_roll,
        );
        if let Some(camera) = self.camera.as_mut() {
            camera.set_rotation(Vector3::new(
                (sx + mp).to_radians(),
                sy.to_radians(),
                (roll + sz + mr + step_roll).to_radians(),
            ));
        }
    }

    fn update_hands(&mut self, dt: f32) {
        let max = self.deadzone_degrees;
        let ads = self.ads_t;
        let sway_scale = f32_lerp(1.0, 0.15, ads);
        let sway_x = (self.aim_offset.x / max.x).clamp(-1.0, 1.0) * self.hands_horizontal_sway;
        let sway_y = -(self.aim_offset.y / max.y).clamp(-1.0, 1.0) * self.hands_vertical_sway;
        // Aiming up: the arms barely rise and the gun tilts up toward the crosshair instead.
        let sway_y = if sway_y > 0.0 { sway_y * 0.3 } else { sway_y };

        let Some(camera_pos) = self.camera.as_ref().map(|c| c.get_global_position()) else {
            return;
        };
        let z_distance = self.crosshair_world_pos.distance_to(camera_pos).clamp(0.0, 0.25);

        let hip = Vector3::new(sway_x * sway_scale + 0.06, sway_y * sway_scale - 0.155, -z_distance);
        let ads_pos = Vector3::new(sway_x * sway_scale, sway_y * sway_scale - 0.095, -z_distance);
        let turn_lag = Vector3::new(
            self.look_yaw_vel * self.hands_turn_lag,
            -self.look_pitch_vel * self.hands_turn_lag,
            0.0,
        );
        // Arm swing: the gun hand rises and drifts out on one step, the off hand on the other.
        let w = self.walk_amt * f32_lerp(1.0, 0.25, ads);
        let bt = self.bob_time;
        let swing = Vector3::new(
            (bt * 0.5).sin() * 0.012 * w,
            ((bt * 0.5).cos() * 0.5 + 0.5) * -0.012 * w - (bt.sin().abs()) * 0.006 * w,
            (bt * 0.5).sin() * 0.01 * w,
        );
        let breath = Vector3::new(0.0, (self.idle_time * 1.7).sin() * 0.0025, (self.idle_time * 0.9).sin() * 0.002)
            * f32_lerp(1.0, 0.3, ads);
        let target = vec3_lerp(hip, ads_pos, ads) + turn_lag + swing + breath;
        let look_target = self.crosshair_world_pos;

        // Recoil: the hit drives the arms back fast; after a short reaction time the
        // muscles push the gun back to where it was, hard at first, then settling,
        // without ever swinging past it. No spring, no wobble.
        let take = self.hands_kick_pending * (1.0 - (-dt * 90.0).exp());
        self.hands_kick_pending -= take;
        self.hands_kick += take * 0.8;
        self.hands_kick_slow += take * 0.2;
        if self.hands_kick_hold > 0.0 {
            self.hands_kick_hold -= dt;
            // bracing: barely gives back while absorbing
            self.hands_kick *= (-dt * 2.0).exp();
        } else {
            self.hands_kick *= (-dt * 24.0).exp();
        }
        self.hands_kick_slow *= (-dt * 6.5).exp();
        let k = self.hands_kick + self.hands_kick_slow;
        // Corrections come in small discrete jerks (~30 Hz picks, snapped to fast),
        // sized by how hard the arms are still working.
        self.hands_twitch_clock -= dt;
        if self.hands_twitch_clock <= 0.0 {
            self.hands_twitch_clock = godot::global::randf_range(0.025, 0.045) as f32;
            let r = |a: f32| godot::global::randf_range(-a as f64, a as f64) as f32;
            self.hands_twitch_target = Vector3::new(r(1.0), r(1.0), r(0.5)) * self.hands_kick.min(1.0);
        }
        self.hands_twitch = damp_v3(self.hands_twitch, self.hands_twitch_target, 55.0, dt);
        let tw = self.hands_twitch;
        let kick_offset = Vector3::new(0.004 * tw.x, 0.035 * k + 0.003 * tw.y, self.hands_kick_back * k);
        let kick_pitch = (self.hands_kick_degrees * k + 1.2 * tw.y).to_radians();
        // the shot twists the gun a little to one side; the wrists take it out with the rest
        let kick_yaw = (5.0 * self.hands_kick_side * k + 0.8 * tw.x).to_radians();
        let kick_roll = (7.0 * self.hands_kick_side * k + 1.0 * tw.z).to_radians();
        // vault / climb: the gun swings down and out of the way
        self.gun_drop = damp(self.gun_drop, self.trav_pose.gun_drop, 16.0, dt);
        let d = self.gun_drop;
        let kick_offset = kick_offset + Vector3::new(0.05 * d, -0.26 * d, 0.1 * d);

        let current_rest = self.hands_rest;
        if let Some(hands) = self.hands.as_mut() {
            let rest = current_rest.unwrap_or_else(|| hands.get_position());
            let rest = damp_v3(rest, target, 14.0, dt);
            hands.set_position(rest + kick_offset);
            if hands.get_global_position().distance_to(look_target) > 0.05 {
                hands.look_at(look_target);
            }
            hands.rotate_object_local(Vector3::UP, kick_yaw);
            hands.rotate_object_local(Vector3::RIGHT, kick_pitch - 0.95 * d);
            hands.rotate_object_local(Vector3::FORWARD, kick_roll);
            hands.rotate_object_local(Vector3::FORWARD, -0.45 * d);
            self.hands_rest = Some(rest);
        }
    }

    /// Off hand: normally the "Support" glove on the gun (two-handed hold, so it
    /// kicks, sways and reloads with the revolver). Near a wall it lets go: the free
    /// open hand blends from the support pose to a palm planted on the wall.
    fn update_left_hand(&mut self, dt: f32, _real_dt: f32) {
        let Some(mut hand) = self.lefthand.clone() else {
            return;
        };
        let mut hit = None;
        if let Some(mut ray) = self.reach_ray.clone() {
            ray.set_target_position(Vector3::new(0.0, -self.wall_reach, 0.0));
            ray.force_raycast_update();
            if ray.is_colliding() {
                hit = Some((ray.get_collision_point(), ray.get_collision_normal()));
            }
        }
        let reloading = self.gun.as_ref().map(|g| g.bind().reload_pose()).unwrap_or(0.0) > 0.1;
        let plant = smoothstep(0.0, 1.0, self.trav_pose.hand);
        if plant > 0.001 {
            // vault / climb: the hand snaps from the gun onto the edge and stays put in the world
            if let Some(tr) = self.trav.as_ref() {
                let target = tr.hand_transform();
                let from = self
                    .lh_anchor
                    .as_ref()
                    .map(|a| a.get_global_transform())
                    .unwrap_or_else(|| hand.get_global_transform());
                if let Some(s) = self.lh_support.as_mut() {
                    s.set_visible(false);
                }
                hand.set_visible(true);
                let hooked = tr.hand_hooked();
                if let Some(o) = self.lh_open.as_mut() {
                    o.set_visible(!hooked);
                }
                if let Some(r) = self.lh_relaxed.as_mut() {
                    r.set_visible(hooked);
                }
                hand.set_global_transform(from.interpolate_with(&target, plant));
                self.wall_lerp_t = 0.0;
                return;
            }
        }
        if hit.is_some() && !reloading && self.ads_t < 0.5 && self.trav.is_none() {
            self.wall_lerp_t = (self.wall_lerp_t + dt * 6.0).min(1.0);
        } else {
            self.wall_lerp_t = (self.wall_lerp_t - dt * 8.0).max(0.0);
        }
        let reaching = self.wall_lerp_t > 0.001;
        if let Some(s) = self.lh_support.as_mut() {
            s.set_visible(!reaching);
        }
        hand.set_visible(reaching);
        if let Some(o) = self.lh_open.as_mut() {
            o.set_visible(true);
        }
        if let Some(r) = self.lh_relaxed.as_mut() {
            r.set_visible(false);
        }
        if !reaching {
            return;
        }
        let from = self
            .lh_anchor
            .as_ref()
            .map(|a| a.get_global_transform())
            .unwrap_or_else(|| hand.get_global_transform());
        if let Some((p, n)) = hit {
            // Palm on the wall with the wrist pointing back at the left shoulder, so the
            // hand reads as the end of an arm instead of a glove floating on the wall.
            let shoulder = self
                .camera
                .as_ref()
                .map(|c| c.get_global_transform() * Vector3::new(-0.2, -0.32, 0.12))
                .unwrap_or(p + n * 0.4 + Vector3::DOWN * 0.2);
            let to_shoulder = (shoulder - p).normalized_or_zero();
            let along = (to_shoulder - n * to_shoulder.dot(n)).try_normalized().unwrap_or(Vector3::DOWN);
            let left = n.cross(Vector3::UP).try_normalized().unwrap_or(Vector3::LEFT);
            // in the wall plane: fingers up and a little outward, wrist toward the body
            let along = (along - left * 0.35).normalized();
            let tilt = self.wall_wrist_tilt.clamp(0.0, 1.0) * 0.75;
            let wrist = (along * tilt.cos() + n * tilt.sin()).normalized();
            let fingers = -wrist;
            let palm = (-n - fingers * (-n).dot(fingers)).normalized();
            // keep the fingertips on the surface: lift the palm centre by how far the tilt sinks them
            let lift = 0.018 + 0.075 * tilt.sin();
            // planted a bit below the ray (chest height), so the forearm runs off the bottom of the view
            let at = p + Vector3::DOWN * 0.09 - left * 0.03;
            self.lh_wall = Transform3D::new(Basis::looking_at(palm, fingers, false), at + n * lift);
        }
        let t = smoothstep(0.0, 1.0, self.wall_lerp_t);
        hand.set_global_transform(from.interpolate_with(&self.lh_wall, t));
    }

    fn ray_hit(&self, from: Vector3, to: Vector3) -> Option<(Vector3, Vector3)> {
        let mut exclude = Array::new();
        exclude.push(self.base().get_rid());
        let mut query = PhysicsRayQueryParameters3D::create(from, to)?;
        query.set_exclude(&exclude);
        let mut space = self.base().get_world_3d()?.get_direct_space_state()?;
        let result = space.intersect_ray(&query);
        let pos = result.get("position")?.try_to::<Vector3>().ok()?;
        let normal = result.get("normal")?.try_to::<Vector3>().ok()?;
        Some((pos, normal))
    }

    /// Shoves rigid bodies we ran into (doors, gates, props). Walking leans on them so
    /// they give way gradually; at sprint speed you slam through and keep going.
    fn push_bodies(&mut self, velocity: Vector3) {
        let v = Vector3::new(velocity.x, 0.0, velocity.z);
        let slam = v.length() >= self.door_slam_speed;
        let count = self.base().get_slide_collision_count();
        let mut pushed: Vec<Rid> = Vec::new();
        let mut slammed = false;
        for i in 0..count {
            let Some(c) = self.base_mut().get_slide_collision(i) else { continue };
            let Some(obj) = c.get_collider() else { continue };
            let Ok(mut body) = obj.try_cast::<RigidBody3D>() else { continue };
            let rid = body.get_rid();
            if pushed.contains(&rid) {
                continue;
            }
            let n = c.get_normal();
            let Some(d) = Vector3::new(-n.x, 0.0, -n.z).try_normalized() else { continue };
            let offset = c.get_position() - body.get_global_position();
            let point_v = PhysicsServer3D::singleton()
                .body_get_direct_state(rid)
                .map(|s| s.get_velocity_at_local_position(offset))
                .unwrap_or(Vector3::ZERO);
            let closing = v.dot(d) - point_v.dot(d);
            if closing <= 0.05 {
                continue;
            }
            pushed.push(rid);
            if let Some(door) = body.get_parent().and_then(|p| p.try_cast::<crate::door::Door>().ok()) {
                door.clone().bind_mut().touched();
            }
            let mass = if slam { self.door_slam_mass } else { self.door_push_mass };
            body.apply_impulse_ex(d * (mass * closing)).position(offset).done();
            slammed |= slam;
        }
        if slammed {
            self.trauma = (self.trauma + self.door_slam_shake).min(1.0);
            self.land_vel -= 0.4;
            // barge through rather than stopping dead
            let keep = Vector3::new(v.x, self.base().get_velocity().y, v.z) * self.door_slam_keep;
            self.base_mut().set_velocity(keep);
        }
    }

    /// Starts a vault / mantle / climb if there's something to get over ahead.
    fn try_traverse(&mut self, velocity: Vector3, move_dir: Vector3, on_floor: bool) -> bool {
        let xf = self.base().get_global_transform();
        let feet = xf.origin;
        let facing = -xf.basis.col_c();
        let flat_facing = Vector3::new(facing.x, 0.0, facing.z).normalized_or_zero();
        let Some(dir) = Vector3::new(move_dir.x, 0.0, move_dir.z).try_normalized() else {
            return false;
        };
        // mostly forward → the full set; otherwise only low things, blind
        let blind = dir.dot(flat_facing) < 0.7;
        // blind ones start from the ground only (a jump would let you reach higher stuff)
        if blind && !on_floor {
            return false;
        }
        let (dir, max_height) = if blind {
            (dir, traverse::BLIND_MAX)
        } else {
            (flat_facing, traverse::CLIMB_MAX)
        };
        let found = {
            let this = &*self;
            let mut ray = |a: Vector3, b: Vector3| this.ray_hit(a, b);
            traverse::detect(feet, dir, max_height, &mut ray)
        };
        let Some(mut tr) = found else {
            return false;
        };
        if blind {
            tr.blind = true;
            tr.plant = false;
        }
        if let Some(collision) = self.player_collision.as_mut() {
            collision.set_disabled(true);
        }
        if tr.crouch {
            self.is_crouching = true;
        }
        self.trav_exit_speed = Vector3::new(velocity.x, 0.0, velocity.z).length();
        self.ledge_buffer = 0.0;
        self.trav = Some(tr);
        true
    }

    /// Moves the body along the active traversal; returns the velocity to use.
    fn update_traverse(&mut self, dt: f32, velocity: Vector3) -> Vector3 {
        let Some(mut tr) = self.trav.take() else {
            self.trav_pose = Pose::default();
            return velocity;
        };
        let done = tr.advance(dt);
        let pose = tr.pose();
        self.base_mut().set_global_position(pose.feet);
        self.trav_pose = pose;
        if !done {
            self.trav = Some(tr);
            return Vector3::ZERO;
        }
        if let Some(collision) = self.player_collision.as_mut() {
            collision.set_disabled(false);
        }
        self.trav_pose = Pose::default();
        // carry on moving: a vault keeps your run, a climb leaves you stepping forward
        let (speed, dip) = match tr.kind {
            TraverseKind::Vault => (self.trav_exit_speed.max(self.speed * 0.8), 1.2 + 0.4 * (tr.start.y + tr.height - tr.end.y)),
            TraverseKind::Mantle => (self.speed * 0.5, 0.5),
            TraverseKind::Climb => (self.speed * 0.4, 0.8),
        };
        self.land_vel -= dip;
        tr.inward * speed
    }
}
