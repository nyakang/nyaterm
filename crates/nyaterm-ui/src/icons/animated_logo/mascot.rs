use std::f32::consts::PI;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{
    Animation, AnimationExt as _, App, ClickEvent, ElementId, FillOptions, FillRule, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Path, PathBuilder, PathStyle, Pixels,
    Point, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas,
    div, point, px, rgb,
};

use crate::icons::animated_logo::{
    CAT_PIVOT_X, CAT_PIVOT_Y, ELLIPSE_KAPPA, EYE_CY, EYE_RADIUS, LEFT_EYE_CX, LogoClickHandler,
    RIGHT_EYE_CX, VIEWBOX_SIZE, ease_out_cubic, lerp, smoothstep, smoothstep_unit, window_progress,
};
use crate::theme::ThemePalette;

const EAR_HINGE_PIVOT_X: f32 = 662.0;
const EAR_HINGE_PIVOT_Y: f32 = 324.0;
const WATERMARK_OPACITY_BOOST_MAX: f32 = 0.035;

/// Distinct interactive micro-animations for the NyaTerm cat mascot mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CatMascotAnimationKind {
    /// Gentle feline blink with a subtle head nod (`340 ms`).
    Blink,
    /// Playful single-eye happy-crescent wink with head tilt and ear flick (`540 ms`).
    Wink,
    /// Alert asymmetric radar ear twitches with micro-gaze follow (`580 ms`).
    EarTwitch,
    /// Inquisitive head tilt ("歪头杀") with perked ears and wide curious eyes (`680 ms`).
    CuriousTilt,
    /// Cozy head-pat squish with relaxed ears and smiling `◠ ◠` crescent eyes (`640 ms`).
    HappySquish,
    /// 2.5D parallax left-right patrol glance with perspective eye foreshortening (`740 ms`).
    LookAround,
    /// Perky crouch-and-hop bounce with tall alert ears and cushioned landing (`560 ms`).
    PerkyBounce,
}

impl CatMascotAnimationKind {
    pub const ALL: [Self; 7] = [
        Self::Blink,
        Self::Wink,
        Self::EarTwitch,
        Self::CuriousTilt,
        Self::HappySquish,
        Self::LookAround,
        Self::PerkyBounce,
    ];

    pub const fn duration(self) -> Duration {
        match self {
            Self::Blink => Duration::from_millis(340),
            Self::Wink => Duration::from_millis(540),
            Self::EarTwitch => Duration::from_millis(580),
            Self::CuriousTilt => Duration::from_millis(680),
            Self::HappySquish => Duration::from_millis(640),
            Self::LookAround => Duration::from_millis(740),
            Self::PerkyBounce => Duration::from_millis(560),
        }
    }
}

/// Concrete one-shot mascot animation instance, pairing a choreography kind with left/right handedness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatMascotAnimation {
    pub kind: CatMascotAnimationKind,
    /// Flips asymmetric gestures (wink side, leading ear, tilt side, glance order) left vs. right.
    pub mirror: bool,
}

impl CatMascotAnimation {
    pub const fn new(kind: CatMascotAnimationKind, mirror: bool) -> Self {
        Self { kind, mirror }
    }

    pub const fn duration(self) -> Duration {
        self.kind.duration()
    }

    pub fn pose_at(self, progress: f32) -> CatMascotPose {
        CatMascotPose::evaluate(self, progress)
    }
}

/// Shuffled 7-bag selector that guarantees every [`CatMascotAnimationKind`] appears once per cycle
/// in randomized order while preventing back-to-back repeats across cycle boundaries.
#[derive(Clone, Debug)]
pub struct CatMascotDeck {
    state: u64,
    bag: [CatMascotAnimationKind; CatMascotAnimationKind::ALL.len()],
    cursor: usize,
    last_kind: Option<CatMascotAnimationKind>,
}

impl Default for CatMascotDeck {
    fn default() -> Self {
        Self::from_entropy()
    }
}

impl CatMascotDeck {
    pub fn with_seed(seed: u64) -> Self {
        Self {
            state: mix64(seed ^ 0x9E37_79B9_7F4A_7C15),
            bag: CatMascotAnimationKind::ALL,
            cursor: CatMascotAnimationKind::ALL.len(),
            last_kind: None,
        }
    }

    pub fn from_entropy() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(0x517C_C1B7_2722_0A95);
        Self::with_seed(nanos)
    }

    pub fn next_animation(&mut self) -> CatMascotAnimation {
        self.next_with_entropy(0)
    }

    pub fn next_with_entropy(&mut self, extra_entropy: u64) -> CatMascotAnimation {
        if extra_entropy != 0 {
            self.state = mix64(self.state ^ extra_entropy);
        }
        let len = CatMascotAnimationKind::ALL.len();
        if self.cursor >= len {
            self.bag = CatMascotAnimationKind::ALL;
            for idx in (1..len).rev() {
                let swap_idx = (self.next_u64() as usize) % (idx + 1);
                self.bag.swap(idx, swap_idx);
            }
            if Some(self.bag[0]) == self.last_kind {
                let swap_idx = 1 + ((self.next_u64() as usize) % (len - 1));
                self.bag.swap(0, swap_idx);
            }
            self.cursor = 0;
        }
        let kind = self.bag[self.cursor];
        self.cursor += 1;
        self.last_kind = Some(kind);
        let mirror = (self.next_u64() & 1) == 1;
        CatMascotAnimation { kind, mirror }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix64(self.state)
    }
}

#[inline]
fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Playback mode for [`NyaAnimatedLogoMark`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatMascotPlayback {
    /// Renders the exact resting `icons/logo.svg` silhouette with zero active animation timers.
    Static,
    /// Plays a one-shot mascot animation keyed by `generation`, settling cleanly at rest.
    Animate {
        generation: u64,
        animation: CatMascotAnimation,
    },
}

/// Articulation parameters for a single cat ear relative to its skull hinge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatEarPose {
    /// Outward rotation in radians (`0.0` at rest, `> 0.0` flicks outward, `< 0.0` perks inward).
    pub outward_rad: f32,
    /// Radial stretch along the ear axis (`0.0` at rest, `> 0.0` perks taller).
    pub stretch: f32,
}

impl CatEarPose {
    pub const fn settled() -> Self {
        Self {
            outward_rad: 0.0,
            stretch: 0.0,
        }
    }

    #[inline]
    fn is_settled(self) -> bool {
        self.outward_rad.abs() <= 1e-5 && self.stretch.abs() <= 1e-5
    }
}

/// Articulation parameters for a single eye cutout in `1024` viewBox coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatEyePose {
    pub offset_x: f32,
    pub offset_y: f32,
    pub rx: f32,
    pub ry: f32,
    /// Upward happy crescent arch bow (`0.0` circular/elliptical, `> 0.0` curves into `◠`).
    pub arch: f32,
}

impl CatEyePose {
    pub const fn settled() -> Self {
        Self {
            offset_x: 0.0,
            offset_y: 0.0,
            rx: EYE_RADIUS,
            ry: EYE_RADIUS,
            arch: 0.0,
        }
    }
}

/// Full articulated 2D pose of the NyaTerm cat silhouette at a single normalized instant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatMascotPose {
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation_rad: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    pub left_ear: CatEarPose,
    pub right_ear: CatEarPose,
    pub left_eye: CatEyePose,
    pub right_eye: CatEyePose,
    /// Smooth additive opacity lift (`0.0` at rest) for subtle responsiveness on faded marks.
    pub opacity_boost: f32,
}

impl CatMascotPose {
    pub const fn settled() -> Self {
        Self {
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_rad: 0.0,
            offset_x: 0.0,
            offset_y: 0.0,
            left_ear: CatEarPose::settled(),
            right_ear: CatEarPose::settled(),
            left_eye: CatEyePose::settled(),
            right_eye: CatEyePose::settled(),
            opacity_boost: 0.0,
        }
    }

    pub fn evaluate(animation: CatMascotAnimation, progress: f32) -> Self {
        let u = progress.clamp(0.0, 1.0);
        if u <= 0.0 || u >= 1.0 {
            return Self::settled();
        }
        let dir = if animation.mirror { -1.0 } else { 1.0 };
        let mut pose = match animation.kind {
            CatMascotAnimationKind::Blink => Self::eval_blink(u),
            CatMascotAnimationKind::Wink => Self::eval_wink(u, dir),
            CatMascotAnimationKind::EarTwitch => Self::eval_ear_twitch(u, animation.mirror),
            CatMascotAnimationKind::CuriousTilt => Self::eval_curious_tilt(u, dir),
            CatMascotAnimationKind::HappySquish => Self::eval_happy_squish(u, dir),
            CatMascotAnimationKind::LookAround => Self::eval_look_around(u, dir),
            CatMascotAnimationKind::PerkyBounce => Self::eval_perky_bounce(u),
        };
        let pulse = (PI * u).sin();
        pose.opacity_boost = WATERMARK_OPACITY_BOOST_MAX * pulse * pulse;
        pose
    }

    fn eval_blink(u: f32) -> Self {
        let open = if u < 0.34 {
            1.0 - smoothstep_unit(u / 0.34)
        } else if u < 0.44 {
            0.0
        } else if u < 0.80 {
            lerp(0.0, 1.035, ease_out_cubic((u - 0.44) / 0.36))
        } else {
            lerp(1.035, 1.0, smoothstep_unit((u - 0.80) / 0.20))
        };
        let closed = (1.0 - open).max(0.0);
        let eye = CatEyePose {
            offset_x: 0.0,
            offset_y: 2.0 * closed,
            rx: EYE_RADIUS * (1.0 + 0.04 * closed),
            ry: EYE_RADIUS * open,
            arch: 0.0,
        };
        let ear = CatEarPose {
            outward_rad: (1.8_f32).to_radians() * closed,
            stretch: 0.0,
        };
        Self {
            scale_x: 1.0 + 0.008 * closed,
            scale_y: 1.0 - 0.014 * closed,
            rotation_rad: 0.0,
            offset_x: 0.0,
            offset_y: 3.5 * closed,
            left_ear: ear,
            right_ear: ear,
            left_eye: eye,
            right_eye: eye,
            opacity_boost: 0.0,
        }
    }

    fn eval_wink(u: f32, dir: f32) -> Self {
        let env = hold_envelope(u, 0.26, 0.60);
        // Secondary follow-through flick on the winking-side ear.
        let ear_flick = if u < 0.10 {
            0.0
        } else if u < 0.36 {
            ease_out_cubic((u - 0.10) / 0.26)
        } else if u < 0.62 {
            lerp(1.0, 0.35, smoothstep_unit((u - 0.36) / 0.26))
        } else {
            lerp(0.35, 0.0, smoothstep_unit((u - 0.62) / 0.38))
        };

        let wink_eye = CatEyePose {
            offset_x: 4.0 * dir * env,
            offset_y: 5.0 * env,
            rx: lerp(EYE_RADIUS, 48.5, env),
            ry: lerp(EYE_RADIUS, 12.5, env),
            arch: 20.5 * env,
        };
        let open_eye = CatEyePose {
            offset_x: 3.5 * dir * env,
            offset_y: -2.0 * env,
            rx: lerp(EYE_RADIUS, 46.2, env),
            ry: lerp(EYE_RADIUS, 47.0, env),
            arch: 0.0,
        };
        let wink_ear = CatEarPose {
            outward_rad: (13.5_f32).to_radians() * ear_flick,
            stretch: 0.02 * env,
        };
        let steady_ear = CatEarPose {
            outward_rad: (-2.5_f32).to_radians() * env,
            stretch: 0.03 * env,
        };
        let (left_eye, right_eye, left_ear, right_ear) = if dir >= 0.0 {
            (open_eye, wink_eye, steady_ear, wink_ear)
        } else {
            (wink_eye, open_eye, wink_ear, steady_ear)
        };

        Self {
            scale_x: 1.0 + 0.010 * env,
            scale_y: 1.0 - 0.008 * env,
            rotation_rad: (6.5_f32).to_radians() * dir * env,
            offset_x: 4.5 * dir * env,
            offset_y: -4.0 * env,
            left_ear,
            right_ear,
            left_eye,
            right_eye,
            opacity_boost: 0.0,
        }
    }

    fn eval_ear_twitch(u: f32, mirror: bool) -> Self {
        // Leading ear: crisp outward snap (0..18%), slight inward spring overshoot (18..34%), settle (34..50%).
        let lead_angle_deg = if u < 0.18 {
            lerp(0.0, 16.5, ease_out_cubic(u / 0.18))
        } else if u < 0.34 {
            lerp(16.5, -3.2, smoothstep_unit((u - 0.18) / 0.16))
        } else if u < 0.50 {
            lerp(-3.2, 0.0, smoothstep_unit((u - 0.34) / 0.16))
        } else {
            0.0
        };

        // Trailing ear: overlapping double radar twitch (24..94%).
        let trail_angle_deg = if u < 0.24 {
            0.0
        } else if u < 0.40 {
            lerp(0.0, 14.0, ease_out_cubic((u - 0.24) / 0.16))
        } else if u < 0.55 {
            lerp(14.0, 2.0, smoothstep_unit((u - 0.40) / 0.15))
        } else if u < 0.69 {
            lerp(2.0, 10.5, ease_out_cubic((u - 0.55) / 0.14))
        } else if u < 0.94 {
            lerp(10.5, 0.0, smoothstep_unit((u - 0.69) / 0.25))
        } else {
            0.0
        };

        let lead_ear = CatEarPose {
            outward_rad: lead_angle_deg.to_radians(),
            stretch: 0.025 * smoothstep(0.0, 0.18, u) * (1.0 - smoothstep(0.28, 0.50, u)),
        };
        let trail_ear = CatEarPose {
            outward_rad: trail_angle_deg.to_radians(),
            stretch: 0.025 * smoothstep(0.24, 0.40, u) * (1.0 - smoothstep(0.68, 0.94, u)),
        };

        let (left_ear, right_ear, dir) = if mirror {
            (lead_ear, trail_ear, -1.0)
        } else {
            (trail_ear, lead_ear, 1.0)
        };

        // Subtle attentive gaze toward whichever ear is actively listening.
        let attention = (lead_angle_deg / 16.5) - 0.85 * (trail_angle_deg / 14.0);
        let eye = CatEyePose {
            offset_x: 5.5 * dir * attention,
            offset_y: -2.0 * attention.abs(),
            rx: EYE_RADIUS + 1.4 * attention.abs(),
            ry: EYE_RADIUS + 1.8 * attention.abs(),
            arch: 0.0,
        };

        Self {
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_rad: (1.8_f32).to_radians() * dir * attention,
            offset_x: 1.5 * dir * attention,
            offset_y: -1.5 * attention.abs(),
            left_ear,
            right_ear,
            left_eye: eye,
            right_eye: eye,
            opacity_boost: 0.0,
        }
    }

    fn eval_curious_tilt(u: f32, dir: f32) -> Self {
        // Brief anticipation dip (0..14%) before tilting into an inquisitive "nya?" hold (14..68%).
        let dip = smoothstep(0.0, 0.08, u) * (1.0 - smoothstep(0.08, 0.22, u));
        let tilt_env = if u < 0.10 {
            0.0
        } else if u < 0.42 {
            ease_out_cubic((u - 0.10) / 0.32)
        } else if u < 0.68 {
            // Subtle living micro-drift while holding the curious head tilt.
            1.0 + 0.04 * (PI * (u - 0.42) / 0.26).sin()
        } else {
            1.0 - smoothstep_unit((u - 0.68) / 0.32)
        };

        let eye = CatEyePose {
            offset_x: 6.0 * dir * tilt_env,
            offset_y: -4.5 * tilt_env,
            rx: lerp(EYE_RADIUS, 47.2, tilt_env.min(1.0)),
            ry: lerp(EYE_RADIUS, 48.4, tilt_env.min(1.0)),
            arch: 0.0,
        };
        let upper_ear = CatEarPose {
            outward_rad: (-5.0_f32).to_radians() * tilt_env,
            stretch: 0.065 * tilt_env,
        };
        let lower_ear = CatEarPose {
            outward_rad: (3.5_f32).to_radians() * tilt_env,
            stretch: 0.040 * tilt_env,
        };
        let (left_ear, right_ear) = if dir >= 0.0 {
            (upper_ear, lower_ear)
        } else {
            (lower_ear, upper_ear)
        };

        Self {
            scale_x: 1.0 + 0.012 * dip,
            scale_y: 1.0 - 0.015 * dip + 0.012 * tilt_env,
            rotation_rad: (10.5_f32).to_radians() * dir * tilt_env,
            offset_x: 7.5 * dir * tilt_env,
            offset_y: 3.5 * dip - 4.0 * tilt_env,
            left_ear,
            right_ear,
            left_eye: eye,
            right_eye: eye,
            opacity_boost: 0.0,
        }
    }

    fn eval_happy_squish(u: f32, dir: f32) -> Self {
        // Cozy pat squish (0..64%) followed by a soft elastic rebound (64..86%) and settle (86..100%).
        let squish = if u < 0.24 {
            ease_out_cubic(u / 0.24)
        } else if u < 0.60 {
            1.0
        } else if u < 0.78 {
            1.0 - smoothstep_unit((u - 0.60) / 0.18)
        } else {
            0.0
        };
        let rebound = if u < 0.64 || u >= 1.0 {
            0.0
        } else if u < 0.80 {
            smoothstep_unit((u - 0.64) / 0.16)
        } else {
            1.0 - smoothstep_unit((u - 0.80) / 0.20)
        };

        // Gentle purr sway while being patted.
        let sway_window = smoothstep(0.14, 0.28, u) * (1.0 - smoothstep(0.56, 0.72, u));
        let sway = (2.0 * PI * window_progress(u, 0.16, 0.68)).sin() * sway_window * dir;

        let smile = hold_envelope(u, 0.22, 0.62);
        let eye = CatEyePose {
            offset_x: 2.0 * sway,
            offset_y: 5.5 * smile,
            rx: lerp(EYE_RADIUS, 48.5, smile),
            ry: lerp(EYE_RADIUS, 12.5, smile),
            arch: 21.0 * smile,
        };
        let ear = CatEarPose {
            outward_rad: (12.5_f32).to_radians() * squish - (2.5_f32).to_radians() * rebound,
            stretch: -0.03 * squish + 0.025 * rebound,
        };

        Self {
            scale_x: 1.0 + 0.068 * squish - 0.018 * rebound,
            scale_y: 1.0 - 0.078 * squish + 0.024 * rebound,
            rotation_rad: (2.4_f32).to_radians() * sway,
            offset_x: 3.5 * sway,
            offset_y: 15.0 * squish - 4.0 * rebound,
            left_ear: ear,
            right_ear: ear,
            left_eye: eye,
            right_eye: eye,
            opacity_boost: 0.0,
        }
    }

    fn eval_look_around(u: f32, dir: f32) -> Self {
        // Gaze target normalized in `-1.0..=1.0`: look toward `-dir` first, sweep to `+dir`, return center.
        let gaze = if u < 0.26 {
            -ease_out_cubic(u / 0.26)
        } else if u < 0.36 {
            -1.0
        } else if u < 0.62 {
            lerp(-1.0, 1.0, smoothstep_unit((u - 0.36) / 0.26))
        } else if u < 0.74 {
            1.0
        } else {
            lerp(1.0, 0.0, smoothstep_unit((u - 0.74) / 0.26))
        } * dir;

        let abs_gaze = gaze.abs();
        let eye_dx = 22.0 * gaze;
        // 2.5D spherical foreshortening: the eye on the turned-toward cheek narrows slightly in X.
        let left_foreshorten = (-gaze).max(0.0);
        let right_foreshorten = gaze.max(0.0);

        let left_eye = CatEyePose {
            offset_x: eye_dx,
            offset_y: -3.0 * abs_gaze,
            rx: EYE_RADIUS * (1.0 - 0.075 * left_foreshorten + 0.02 * right_foreshorten),
            ry: EYE_RADIUS * (1.0 + 0.035 * abs_gaze),
            arch: 0.0,
        };
        let right_eye = CatEyePose {
            offset_x: eye_dx,
            offset_y: -3.0 * abs_gaze,
            rx: EYE_RADIUS * (1.0 - 0.075 * right_foreshorten + 0.02 * left_foreshorten),
            ry: EYE_RADIUS * (1.0 + 0.035 * abs_gaze),
            arch: 0.0,
        };

        let left_ear = CatEarPose {
            outward_rad: (6.5_f32).to_radians() * left_foreshorten
                - (2.5_f32).to_radians() * right_foreshorten,
            stretch: 0.035 * abs_gaze,
        };
        let right_ear = CatEarPose {
            outward_rad: (6.5_f32).to_radians() * right_foreshorten
                - (2.5_f32).to_radians() * left_foreshorten,
            stretch: 0.035 * abs_gaze,
        };

        Self {
            scale_x: 1.0 - 0.012 * abs_gaze,
            scale_y: 1.0 + 0.008 * abs_gaze,
            rotation_rad: (2.4_f32).to_radians() * gaze,
            offset_x: 8.5 * gaze,
            offset_y: -2.5 * abs_gaze,
            left_ear,
            right_ear,
            left_eye,
            right_eye,
            opacity_boost: 0.0,
        }
    }

    fn eval_perky_bounce(u: f32) -> Self {
        // Stage 1 (0..18%): crouch anticipation.
        // Stage 2 (18..54%): upward hop with tall perked ears.
        // Stage 3 (54..78%): cushioned landing squash + ear inertia follow-through.
        // Stage 4 (78..100%): smooth settle to rest.
        let (scale_x, scale_y, offset_y, ear_deg, ear_stretch, eye_scale, eye_dy) = if u < 0.18 {
            let t = smoothstep_unit(u / 0.18);
            (
                lerp(1.0, 1.045, t),
                lerp(1.0, 0.945, t),
                lerp(0.0, 11.0, t),
                lerp(0.0, 6.5, t),
                lerp(0.0, -0.02, t),
                lerp(1.0, 0.97, t),
                lerp(0.0, 2.5, t),
            )
        } else if u < 0.42 {
            let t = ease_out_cubic((u - 0.18) / 0.24);
            (
                lerp(1.045, 0.962, t),
                lerp(0.945, 1.048, t),
                lerp(11.0, -26.0, t),
                lerp(6.5, -5.0, t),
                lerp(-0.02, 0.065, t),
                lerp(0.97, 1.065, t),
                lerp(2.5, -4.5, t),
            )
        } else if u < 0.68 {
            let t = smoothstep_unit((u - 0.42) / 0.26);
            (
                lerp(0.962, 1.032, t),
                lerp(1.048, 0.968, t),
                lerp(-26.0, 7.0, t),
                lerp(-5.0, 5.5, t),
                lerp(0.065, -0.015, t),
                lerp(1.065, 0.99, t),
                lerp(-4.5, 1.5, t),
            )
        } else {
            let t = smoothstep_unit((u - 0.68) / 0.32);
            (
                lerp(1.032, 1.0, t),
                lerp(0.968, 1.0, t),
                lerp(7.0, 0.0, t),
                lerp(5.5, 0.0, t),
                lerp(-0.015, 0.0, t),
                lerp(0.99, 1.0, t),
                lerp(1.5, 0.0, t),
            )
        };

        let ear = CatEarPose {
            outward_rad: ear_deg.to_radians(),
            stretch: ear_stretch,
        };
        let eye = CatEyePose {
            offset_x: 0.0,
            offset_y: eye_dy,
            rx: EYE_RADIUS * eye_scale,
            ry: EYE_RADIUS * eye_scale,
            arch: 0.0,
        };

        Self {
            scale_x,
            scale_y,
            rotation_rad: 0.0,
            offset_x: 0.0,
            offset_y,
            left_ear: ear,
            right_ear: ear,
            left_eye: eye,
            right_eye: eye,
            opacity_boost: 0.0,
        }
    }
}

#[inline]
fn hold_envelope(u: f32, rise_end: f32, hold_end: f32) -> f32 {
    if u < rise_end {
        ease_out_cubic(u / rise_end)
    } else if u < hold_end {
        1.0
    } else {
        1.0 - smoothstep_unit((u - hold_end) / (1.0 - hold_end))
    }
}

#[derive(Clone, Copy)]
struct WeightedCubic {
    c1: [f32; 2],
    w1: f32,
    c2: [f32; 2],
    w2: f32,
    to: [f32; 2],
    w_to: f32,
}

const RIGHT_HALF_START: [f32; 2] = [512.0, 826.0];

/// Right-half silhouette (`(512, 826)` -> `(512, 299)`) annotated with ear-articulation weights.
///
/// Segment 6 (`(620, 220)` -> `(560, 278)`) uses collinear `1/3` and `2/3` Bézier control points so
/// it is geometrically identical to `logo.svg`'s straight `L 560 278` at rest while bending smoothly
/// into the skull hinge during ear flicks.
const WEIGHTED_RIGHT_HALF: [WeightedCubic; 8] = [
    WeightedCubic {
        c1: [662.0, 826.0],
        w1: 0.0,
        c2: [786.0, 724.0],
        w2: 0.0,
        to: [808.0, 590.0],
        w_to: 0.0,
    },
    WeightedCubic {
        c1: [816.0, 541.0],
        w1: 0.0,
        c2: [809.0, 491.0],
        w2: 0.0,
        to: [788.0, 448.0],
        w_to: 0.0,
    },
    WeightedCubic {
        c1: [773.0, 417.0],
        w1: 0.0,
        c2: [765.0, 385.0],
        w2: 0.0,
        to: [765.0, 350.0],
        w_to: 0.0,
    },
    WeightedCubic {
        c1: [765.0, 307.0],
        w1: 0.35,
        c2: [767.0, 267.0],
        w2: 0.78,
        to: [753.0, 226.0],
        w_to: 0.95,
    },
    WeightedCubic {
        c1: [745.0, 202.0],
        w1: 1.0,
        c2: [727.0, 187.0],
        w2: 1.0,
        to: [704.0, 183.0],
        w_to: 1.0,
    },
    WeightedCubic {
        c1: [676.0, 178.0],
        w1: 1.0,
        c2: [649.0, 193.0],
        w2: 0.94,
        to: [620.0, 220.0],
        w_to: 0.76,
    },
    WeightedCubic {
        c1: [600.0, 239.333_33],
        w1: 0.46,
        c2: [580.0, 258.666_66],
        w2: 0.16,
        to: [560.0, 278.0],
        w_to: 0.0,
    },
    WeightedCubic {
        c1: [546.0, 292.0],
        w1: 0.0,
        c2: [529.0, 299.0],
        w2: 0.0,
        to: [512.0, 299.0],
        w_to: 0.0,
    },
];

#[inline]
fn deform_right_ear_point(pt: [f32; 2], weight: f32, ear: CatEarPose) -> [f32; 2] {
    if weight <= 0.0 || ear.is_settled() {
        return pt;
    }
    let angle = ear.outward_rad * weight;
    let scale = 1.0 + ear.stretch * weight;
    let dx = (pt[0] - EAR_HINGE_PIVOT_X) * scale;
    let dy = (pt[1] - EAR_HINGE_PIVOT_Y) * scale;
    let (sin_a, cos_a) = angle.sin_cos();
    [
        EAR_HINGE_PIVOT_X + dx * cos_a - dy * sin_a,
        EAR_HINGE_PIVOT_Y + dx * sin_a + dy * cos_a,
    ]
}

struct MascotMapper {
    origin: Point<Pixels>,
    unit: f32,
    scale_x: f32,
    scale_y: f32,
    cos_rot: f32,
    sin_rot: f32,
    offset_x: f32,
    offset_y: f32,
}

impl MascotMapper {
    fn new(origin: Point<Pixels>, side_px: f32, pose: CatMascotPose) -> Self {
        let (sin_rot, cos_rot) = pose.rotation_rad.sin_cos();
        Self {
            origin,
            unit: side_px / VIEWBOX_SIZE,
            scale_x: pose.scale_x,
            scale_y: pose.scale_y,
            cos_rot,
            sin_rot,
            offset_x: pose.offset_x,
            offset_y: pose.offset_y,
        }
    }

    #[inline]
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        let sx = (x - CAT_PIVOT_X) * self.scale_x;
        let sy = (y - CAT_PIVOT_Y) * self.scale_y;
        let rx = sx * self.cos_rot - sy * self.sin_rot;
        let ry = sx * self.sin_rot + sy * self.cos_rot;
        let vx = CAT_PIVOT_X + rx + self.offset_x;
        let vy = CAT_PIVOT_Y + ry + self.offset_y;
        point(
            self.origin.x + px(vx * self.unit),
            self.origin.y + px(vy * self.unit),
        )
    }
}

#[inline]
fn push_mascot_cubic(
    builder: &mut PathBuilder,
    mapper: &MascotMapper,
    c1: [f32; 2],
    c2: [f32; 2],
    to: [f32; 2],
) {
    builder.cubic_bezier_to(
        mapper.at(to[0], to[1]),
        mapper.at(c1[0], c1[1]),
        mapper.at(c2[0], c2[1]),
    );
}

fn append_articulated_silhouette(
    builder: &mut PathBuilder,
    mapper: &MascotMapper,
    left_ear: CatEarPose,
    right_ear: CatEarPose,
) {
    builder.move_to(mapper.at(RIGHT_HALF_START[0], RIGHT_HALF_START[1]));
    for seg in WEIGHTED_RIGHT_HALF {
        let c1 = deform_right_ear_point(seg.c1, seg.w1, right_ear);
        let c2 = deform_right_ear_point(seg.c2, seg.w2, right_ear);
        let to = deform_right_ear_point(seg.to, seg.w_to, right_ear);
        push_mascot_cubic(builder, mapper, c1, c2, to);
    }

    let mirror_x = |pt: [f32; 2]| [VIEWBOX_SIZE - pt[0], pt[1]];
    for idx in (0..WEIGHTED_RIGHT_HALF.len()).rev() {
        let seg = WEIGHTED_RIGHT_HALF[idx];
        let (prev_pt, prev_w) = if idx == 0 {
            (RIGHT_HALF_START, 0.0)
        } else {
            let prev = WEIGHTED_RIGHT_HALF[idx - 1];
            (prev.to, prev.w_to)
        };
        let c1 = mirror_x(deform_right_ear_point(seg.c2, seg.w2, left_ear));
        let c2 = mirror_x(deform_right_ear_point(seg.c1, seg.w1, left_ear));
        let to = mirror_x(deform_right_ear_point(prev_pt, prev_w, left_ear));
        push_mascot_cubic(builder, mapper, c1, c2, to);
    }
    builder.close();
}

fn append_articulated_eye(
    builder: &mut PathBuilder,
    mapper: &MascotMapper,
    base_cx: f32,
    eye: CatEyePose,
) {
    if eye.rx < 0.8 || eye.ry < 0.8 {
        return;
    }
    let cx = base_cx + eye.offset_x;
    let cy = EYE_CY + eye.offset_y;
    let rx = eye.rx;
    let ry = eye.ry;
    let kx = rx * ELLIPSE_KAPPA;
    let ky = ry * ELLIPSE_KAPPA;
    // Area-preserving vertical parabolic shear (`y' = y + (-0.75 + u^2) * arch`):
    // reduces identically to a circle/ellipse at `arch = 0` and bends smoothly into `◠`
    // while keeping vertical thickness `2 * ry` positive everywhere.
    let mid_y = cy - 0.75 * eye.arch;
    let cap_y = cy + 0.25 * eye.arch;

    builder.move_to(mapper.at(cx, mid_y - ry));
    push_mascot_cubic(
        builder,
        mapper,
        [cx + kx, mid_y - ry],
        [cx + rx, cap_y - ky],
        [cx + rx, cap_y],
    );
    push_mascot_cubic(
        builder,
        mapper,
        [cx + rx, cap_y + ky],
        [cx + kx, mid_y + ry],
        [cx, mid_y + ry],
    );
    push_mascot_cubic(
        builder,
        mapper,
        [cx - kx, mid_y + ry],
        [cx - rx, cap_y + ky],
        [cx - rx, cap_y],
    );
    push_mascot_cubic(
        builder,
        mapper,
        [cx - rx, cap_y - ky],
        [cx - kx, mid_y - ry],
        [cx, mid_y - ry],
    );
    builder.close();
}

/// Builds the even-odd filled cat mascot path for [`CatMascotPose`].
pub fn build_mascot_fill_path(
    origin: Point<Pixels>,
    side_px: f32,
    pose: CatMascotPose,
) -> Option<Path> {
    if side_px <= 0.0 {
        return None;
    }
    let mapper = MascotMapper::new(origin, side_px, pose);
    let mut builder = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
        fill_rule: FillRule::EvenOdd,
    }));
    append_articulated_silhouette(&mut builder, &mapper, pose.left_ear, pose.right_ear);
    append_articulated_eye(&mut builder, &mapper, LEFT_EYE_CX, pose.left_eye);
    append_articulated_eye(&mut builder, &mapper, RIGHT_EYE_CX, pose.right_eye);
    builder.build().ok()
}

fn paint_mascot_mark(
    bounds: gpui::Bounds<Pixels>,
    mark_color: Hsla,
    base_opacity: f32,
    pose: CatMascotPose,
    window: &mut Window,
) {
    let side_px = f32::from(bounds.size.width.min(bounds.size.height));
    let opacity = (base_opacity + pose.opacity_boost).clamp(0.0, 1.0);
    if opacity <= 0.001 {
        return;
    }
    if let Some(fill_path) = build_mascot_fill_path(bounds.origin, side_px, pose) {
        window.paint_path(fill_path, mark_color.opacity(opacity));
    }
}

/// Interactive faded NyaTerm cat watermark used on the empty/startup workbench surface.
#[derive(IntoElement)]
pub struct NyaAnimatedLogoMark {
    id: ElementId,
    palette: ThemePalette,
    size_px: f32,
    opacity: f32,
    playback: CatMascotPlayback,
    debug_selector: Option<SharedString>,
    on_click: Option<LogoClickHandler>,
}

impl NyaAnimatedLogoMark {
    pub fn new(
        id: impl Into<ElementId>,
        palette: ThemePalette,
        size_px: f32,
        opacity: f32,
        playback: CatMascotPlayback,
    ) -> Self {
        Self {
            id: id.into(),
            palette,
            size_px,
            opacity,
            playback,
            debug_selector: None,
            on_click: None,
        }
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        self.debug_selector = Some(selector.into());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for NyaAnimatedLogoMark {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let reduce_motion = cx.reduce_motion();
        let mark_color: Hsla = rgb(self.palette.text_muted).into();
        let base_opacity = self.opacity;
        let playback = if reduce_motion {
            CatMascotPlayback::Static
        } else {
            self.playback
        };

        let mark = match playback {
            CatMascotPlayback::Static => canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    paint_mascot_mark(
                        bounds,
                        mark_color,
                        base_opacity,
                        CatMascotPose::settled(),
                        window,
                    );
                },
            )
            .size_full()
            .into_any_element(),
            CatMascotPlayback::Animate {
                generation,
                animation,
            } => div()
                .size_full()
                .with_animation(
                    ("nya-mascot-logo", generation),
                    Animation::new(animation.duration()),
                    move |shell, progress| {
                        let pose = animation.pose_at(progress);
                        shell.child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, (), window, _| {
                                    paint_mascot_mark(
                                        bounds,
                                        mark_color,
                                        base_opacity,
                                        pose,
                                        window,
                                    );
                                },
                            )
                            .size_full(),
                        )
                    },
                )
                .into_any_element(),
        };

        let mut container = div()
            .id(self.id)
            .size(px(self.size_px))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(mark);

        if let Some(selector) = self.debug_selector {
            container = container.debug_selector(move || selector.to_string());
        }
        if let Some(on_click) = self.on_click {
            if !reduce_motion {
                container = container.cursor_pointer();
            }
            container = container.on_click(move |event, window, cx| on_click(event, window, cx));
        }

        container
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Arc;
    use std::time::Duration;

    use gpui::{
        AppContext as _, Context, HeadlessAppContext, NoopTextSystem, Render, Window, font, point,
        px, size,
    };

    use crate::icons::animated_logo::{
        AboutLogoPose, CatMascotAnimation, CatMascotAnimationKind, CatMascotDeck,
        CatMascotPlayback, CatMascotPose, NyaAnimatedLogoMark, build_cat_fill_path,
        build_mascot_fill_path,
    };
    use crate::{apply_component_theme, theme_palette};

    #[test]
    fn settled_mascot_matches_exact_about_logo_bounds_and_restores_at_endpoints() {
        let origin = point(px(0.), px(0.));
        let reference =
            build_cat_fill_path(origin, 256.0, AboutLogoPose::settled()).expect("about fill path");
        let mascot = build_mascot_fill_path(origin, 256.0, CatMascotPose::settled())
            .expect("mascot fill path");
        let ref_bounds = reference.bounds();
        let mascot_bounds = mascot.bounds();
        assert!((f32::from(ref_bounds.origin.x - mascot_bounds.origin.x)).abs() < 0.05);
        assert!((f32::from(ref_bounds.origin.y - mascot_bounds.origin.y)).abs() < 0.05);
        assert!((f32::from(ref_bounds.size.width - mascot_bounds.size.width)).abs() < 0.05);
        assert!((f32::from(ref_bounds.size.height - mascot_bounds.size.height)).abs() < 0.05);

        for kind in CatMascotAnimationKind::ALL {
            for mirror in [false, true] {
                let anim = CatMascotAnimation::new(kind, mirror);
                assert_eq!(anim.pose_at(0.0), CatMascotPose::settled());
                assert_eq!(anim.pose_at(1.0), CatMascotPose::settled());

                for step in 1..20 {
                    let u = step as f32 / 20.0;
                    let pose = anim.pose_at(u);
                    let path =
                        build_mascot_fill_path(origin, 256.0, pose).expect("valid deformed path");
                    let bounds = path.bounds();
                    assert!(
                        bounds.origin.x >= px(12.)
                            && bounds.origin.y >= px(8.)
                            && bounds.right() <= px(244.)
                            && bounds.bottom() <= px(248.),
                        "{kind:?} (mirror={mirror}) clipped outside safe viewBox at u={u}: {bounds:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn each_mascot_animation_expresses_its_distinct_anatomy_motion() {
        let blink_mid = CatMascotAnimation::new(CatMascotAnimationKind::Blink, false).pose_at(0.38);
        assert_eq!(blink_mid.left_eye.ry, 0.0);
        assert_eq!(blink_mid.right_eye.ry, 0.0);

        let wink_right = CatMascotAnimation::new(CatMascotAnimationKind::Wink, false).pose_at(0.40);
        assert!(wink_right.right_eye.arch > 15.0);
        assert!(wink_right.right_eye.ry < 16.0);
        assert!(wink_right.left_eye.ry > 44.0);
        assert!(wink_right.right_ear.outward_rad > 0.05);
        let wink_left = CatMascotAnimation::new(CatMascotAnimationKind::Wink, true).pose_at(0.40);
        assert!(wink_left.left_eye.arch > 15.0);
        assert!(wink_left.right_eye.ry > 44.0);

        let ear_lead =
            CatMascotAnimation::new(CatMascotAnimationKind::EarTwitch, false).pose_at(0.16);
        let ear_trail =
            CatMascotAnimation::new(CatMascotAnimationKind::EarTwitch, false).pose_at(0.40);
        assert!(ear_lead.right_ear.outward_rad > 0.20);
        assert_eq!(ear_lead.left_ear.outward_rad, 0.0);
        assert!(ear_trail.left_ear.outward_rad > 0.20);

        let tilt =
            CatMascotAnimation::new(CatMascotAnimationKind::CuriousTilt, false).pose_at(0.50);
        assert!(tilt.rotation_rad > 0.15);
        assert!(tilt.left_ear.stretch > 0.04);
        assert!(tilt.left_eye.ry > 47.0);

        let squish =
            CatMascotAnimation::new(CatMascotAnimationKind::HappySquish, false).pose_at(0.35);
        assert!(squish.scale_x > 1.05 && squish.scale_y < 0.94);
        assert!(squish.left_eye.arch > 18.0 && squish.right_eye.arch > 18.0);
        assert!(squish.left_ear.outward_rad > 0.15);

        let glance_a =
            CatMascotAnimation::new(CatMascotAnimationKind::LookAround, false).pose_at(0.30);
        let glance_b =
            CatMascotAnimation::new(CatMascotAnimationKind::LookAround, false).pose_at(0.68);
        assert!(glance_a.left_eye.offset_x < -18.0);
        assert!(glance_a.left_eye.rx < glance_a.right_eye.rx);
        assert!(glance_b.right_eye.offset_x > 18.0);
        assert!(glance_b.right_eye.rx < glance_b.left_eye.rx);

        let hop_peak =
            CatMascotAnimation::new(CatMascotAnimationKind::PerkyBounce, false).pose_at(0.42);
        assert!(hop_peak.offset_y < -20.0);
        assert!(hop_peak.scale_y > 1.03);
    }

    #[test]
    fn mascot_deck_covers_all_seven_animations_per_bag_without_back_to_back_repeats() {
        for seed in [1_u64, 42, 999, 0xCAFE_BABE] {
            let mut deck = CatMascotDeck::with_seed(seed);
            let mut prev: Option<CatMascotAnimationKind> = None;
            for cycle in 0..4 {
                let mut seen = HashSet::new();
                for step in 0..CatMascotAnimationKind::ALL.len() {
                    let next = deck.next_animation();
                    assert_ne!(
                        Some(next.kind),
                        prev,
                        "consecutive duplicate {:?} at seed={seed} cycle={cycle} step={step}",
                        next.kind
                    );
                    seen.insert(next.kind);
                    prev = Some(next.kind);
                }
                assert_eq!(seen.len(), CatMascotAnimationKind::ALL.len());
            }
        }
    }

    struct MascotFixture {
        playback: CatMascotPlayback,
    }

    impl Render for MascotFixture {
        fn render(
            &mut self,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> impl gpui::IntoElement {
            NyaAnimatedLogoMark::new(
                "startup-mascot",
                theme_palette("github-dark"),
                256.0,
                0.13,
                self.playback,
            )
        }
    }

    #[test]
    fn animated_logo_mark_renders_across_all_variants_and_reduced_motion() {
        for reduce_motion in [false, true] {
            let mut cx = HeadlessAppContext::new(Arc::new(NoopTextSystem::new()));
            cx.update(|cx| {
                gpui_kit::init(cx);
                apply_component_theme(theme_palette("github-dark"), font("Arial"), px(12.), cx);
                cx.set_reduce_motion(reduce_motion);
            });
            let view = cx.new(|_| MascotFixture {
                playback: CatMascotPlayback::Static,
            });
            let window = cx
                .open_window(size(px(280.), px(280.)), |_, _| view.clone())
                .unwrap();

            for (idx, kind) in CatMascotAnimationKind::ALL.into_iter().enumerate() {
                let generation = (idx + 1) as u64;
                let animation = CatMascotAnimation::new(kind, idx % 2 == 1);
                cx.update(|cx| {
                    view.update(cx, |fixture, cx| {
                        fixture.playback = CatMascotPlayback::Animate {
                            generation,
                            animation,
                        };
                        cx.notify();
                    });
                });
                for step_ms in [0, 180, 600] {
                    if step_ms > 0 {
                        cx.background_executor()
                            .advance_clock(Duration::from_millis(step_ms));
                    }
                    cx.update_window(window.into(), |_, window, cx| {
                        window.draw(cx).clear(cx);
                    })
                    .unwrap();
                }
            }
        }
    }
}
