use crate::proto::Pose;
use glam::Quat;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const EYE_W: u32 = 960;
pub const EYE_H: u32 = 1080;
pub const FRAME_W: u32 = EYE_W * 2; // 1920
pub const FRAME_H: u32 = EYE_H; // 1080
pub const FPS: u32 = 60;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub ipd_mm: f32,
    pub fov_h_deg: f32,
    pub panel_dist: f32,
    pub panel_width: f32,
    pub panel_y: f32,
    pub bitrate_mbps: u32,
    pub encoder: String, // auto | amf | nvenc | qsv | x264
    pub passthrough: bool,
    pub passthrough_dist: f32,
    pub steamvr_mode: bool,
    pub capture_x: i32,
    pub capture_y: i32,
    pub capture_pose_delay_ms: f32,
    pub port: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            ipd_mm: 63.0,
            fov_h_deg: 100.0,
            panel_dist: 2.0,
            panel_width: 3.0,
            panel_y: 0.0,
            bitrate_mbps: 60,
            encoder: "auto".into(),
            passthrough: false,
            passthrough_dist: 4.0,
            steamvr_mode: false,
            capture_x: 0,
            capture_y: 0,
            capture_pose_delay_ms: 25.0,
            port: 9000,
        }
    }
}

impl Settings {
    pub fn path() -> PathBuf {
        exe_dir().join("settings.json")
    }
    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), s);
        }
    }
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub struct PoseState {
    pub pose: Pose,
    pub at: Instant,
}

pub struct CamFrame {
    pub seq: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub quat: Quat,
    pub fov_deg: f32,
}

#[derive(Default, Clone, Debug)]
pub struct Stats {
    pub render_ms: f32,
    pub readback_ms: f32,
    pub encode_ms: f32, // frame submitted -> access unit complete
    pub frame_kb: f32,
    pub mbps: f32,
    pub fps: f32,
    pub pose_age_ms: f32,
    pub pose_hz: f32,
    pub cam_fps: f32,
    pub encoder: String,
}

pub struct Shared {
    pub socket: UdpSocket,
    pub pose: Mutex<Option<PoseState>>,
    pub history: Mutex<VecDeque<(Instant, Pose)>>,
    pub client: Mutex<Option<SocketAddr>>,
    pub cam: Mutex<Option<Arc<CamFrame>>>,
    pub recenter: Mutex<Quat>,
    pub steamvr: AtomicBool,
    pub stats: Mutex<Stats>,
}

impl Shared {
    pub fn new(socket: UdpSocket) -> Arc<Self> {
        Arc::new(Shared {
            socket,
            pose: Mutex::new(None),
            history: Mutex::new(VecDeque::new()),
            client: Mutex::new(None),
            cam: Mutex::new(None),
            recenter: Mutex::new(Quat::IDENTITY),
            steamvr: AtomicBool::new(false),
            stats: Mutex::new(Stats::default()),
        })
    }

    pub fn latest_pose(&self) -> Option<(Pose, Instant)> {
        self.pose.lock().unwrap().as_ref().map(|p| (p.pose, p.at))
    }

    /// Head orientation with the recenter yaw applied.
    pub fn apply_recenter(&self, q: Quat) -> Quat {
        (*self.recenter.lock().unwrap() * q).normalize()
    }

    pub fn recenter_now(&self) {
        if let Some((p, _)) = self.latest_pose() {
            let fwd = p.quat * glam::Vec3::NEG_Z;
            let yaw = (-fwd.x).atan2(-fwd.z);
            *self.recenter.lock().unwrap() = Quat::from_rotation_y(-yaw);
        }
    }

    /// Pose from `delay_ms` ago (used when frames come from a screen capture, not from our renderer).
    pub fn pose_delayed(&self, delay_ms: f32) -> Option<Pose> {
        let h = self.history.lock().unwrap();
        let want = Instant::now().checked_sub(std::time::Duration::from_micros((delay_ms * 1000.0) as u64))?;
        h.iter().rev().find(|(t, _)| *t <= want).map(|(_, p)| *p).or_else(|| h.front().map(|(_, p)| *p))
    }
}
