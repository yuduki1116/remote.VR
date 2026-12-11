//! H.264 encoding through an ffmpeg child process (AMD AMF / NVENC / QSV / x264),
//! RTP -> Annex-B reassembly and fragmented UDP delivery to the iPhone.
use crate::proto::*;
use crate::rtp::Depacketizer;
use crate::state::*;
use glam::Quat;
use std::io::Write;
use std::net::UdpSocket;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub struct FrameMeta {
    pub pose_ts_us: u64,
    pub quat: Quat,
    pub fov_h: f32,
    pub fov_v: f32,
    pub created: Instant,
}

#[derive(Clone)]
pub struct EncoderCfg {
    pub kind: String,
    pub bitrate_mbps: u32,
    pub rtp_port: u16,
    pub ffmpeg: PathBuf,
    /// Some((x, y)) = capture the desktop region (SteamVR mode) instead of reading raw frames from stdin.
    pub capture: Option<(i32, i32)>,
    pub fov_h: f32,
    pub fov_v: f32,
    pub pose_delay_ms: f32,
}

pub struct Encoder {
    child: Child,
    tx: Option<SyncSender<Vec<u8>>>,
    metas: Arc<Mutex<Vec<Option<FrameMeta>>>>,
    free: Arc<Mutex<Vec<Vec<u8>>>>,
    frame_idx: u32,
    stop: Arc<AtomicBool>,
    pub kind: String,
}

pub fn find_ffmpeg() -> PathBuf {
    let local = exe_dir().join(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" });
    if local.exists() {
        local
    } else {
        PathBuf::from("ffmpeg")
    }
}

fn kinds_to_try(kind: &str) -> Vec<String> {
    if kind == "auto" {
        ["amf", "nvenc", "qsv", "x264"].iter().map(|s| s.to_string()).collect()
    } else {
        vec![kind.to_string(), "x264".to_string()]
    }
}

fn build_args(cfg: &EncoderCfg, kind: &str) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    let mut push = |s: &str| a.push(s.to_string());
    push("-hide_banner");
    push("-loglevel");
    push("warning");
    match cfg.capture {
        None => {
            for s in [
                "-f", "rawvideo", "-pixel_format", "bgra", "-video_size",
            ] {
                push(s);
            }
            push(&format!("{}x{}", FRAME_W, FRAME_H));
            push("-framerate");
            push(&FPS.to_string());
            push("-i");
            push("-");
        }
        Some((x, y)) => {
            push("-f");
            push("lavfi");
            push("-i");
            push(&format!(
                "ddagrab=output_idx=0:framerate={}:offset_x={}:offset_y={}:video_size={}x{}:draw_mouse=0",
                FPS, x, y, FRAME_W, FRAME_H
            ));
            push("-vf");
            push("hwdownload,format=bgra");
        }
    }
    let br = format!("{}M", cfg.bitrate_mbps);
    match kind {
        "amf" => {
            for s in [
                "-c:v", "h264_amf", "-usage", "ultralowlatency", "-quality", "speed", "-rc", "cbr",
                "-b:v", &br, "-maxrate", &br, "-bf", "0", "-g", "30", "-header_insertion_mode", "idr",
            ] {
                push(s);
            }
        }
        "nvenc" => {
            for s in [
                "-c:v", "h264_nvenc", "-preset", "p1", "-tune", "ull", "-zerolatency", "1", "-rc", "cbr",
                "-b:v", &br, "-bf", "0", "-g", "30", "-forced-idr", "1",
            ] {
                push(s);
            }
        }
        "qsv" => {
            for s in ["-c:v", "h264_qsv", "-preset", "veryfast", "-look_ahead", "0", "-b:v", &br, "-bf", "0", "-g", "30"] {
                push(s);
            }
        }
        _ => {
            for s in [
                "-c:v", "libx264", "-preset", "ultrafast", "-tune", "zerolatency", "-pix_fmt", "yuv420p",
                "-b:v", &br, "-maxrate", &br, "-bufsize", &format!("{}M", (cfg.bitrate_mbps / 30).max(1)),
                "-bf", "0", "-g", "30", "-x264-params", "repeat-headers=1:aud=0",
            ] {
                push(s);
            }
        }
    }
    for s in ["-an", "-fps_mode", "passthrough", "-flush_packets", "1", "-f", "rtp", "-payload_type", "96"] {
        push(s);
    }
    push(&format!("rtp://127.0.0.1:{}?pkt_size=1200", cfg.rtp_port));
    a
}

fn spawn_ffmpeg(cfg: &EncoderCfg, kind: &str) -> anyhow::Result<Child> {
    let mut cmd = Command::new(&cfg.ffmpeg);
    cmd.args(build_args(cfg, kind));
    cmd.stdin(if cfg.capture.is_none() { Stdio::piped() } else { Stdio::null() });
    cmd.stdout(Stdio::null());
    cmd.stderr(Stdio::inherit());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    Ok(cmd.spawn().map_err(|e| anyhow::anyhow!("ffmpegを起動できません ({}): {e}", cfg.ffmpeg.display()))?)
}

impl Encoder {
    /// Starts ffmpeg (trying the configured encoder, then falling back) and the RTP forwarding thread.
    pub fn start(cfg: EncoderCfg, shared: Arc<Shared>) -> anyhow::Result<Encoder> {
        let mut last_err = None;
        for kind in kinds_to_try(&cfg.kind) {
            match Self::try_start(&cfg, &kind, shared.clone()) {
                Ok(e) => {
                    println!("[enc] encoder: {kind}");
                    shared.stats.lock().unwrap().encoder = kind.clone();
                    return Ok(e);
                }
                Err(e) => {
                    eprintln!("[enc] {kind} は使えません: {e}");
                    last_err = Some(e);
                }
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("利用できるエンコーダーがありません")))
    }

    fn try_start(cfg: &EncoderCfg, kind: &str, shared: Arc<Shared>) -> anyhow::Result<Encoder> {
        let rtp_sock = UdpSocket::bind(("127.0.0.1", cfg.rtp_port))?;
        rtp_sock.set_read_timeout(Some(Duration::from_millis(200)))?;
        let mut child = spawn_ffmpeg(cfg, kind)?;
        std::thread::sleep(Duration::from_millis(1200));
        if let Some(status) = child.try_wait()? {
            anyhow::bail!("ffmpegが終了しました ({status})");
        }

        let stop = Arc::new(AtomicBool::new(false));
        let metas: Arc<Mutex<Vec<Option<FrameMeta>>>> = Arc::new(Mutex::new(vec![None; 256]));
        let free: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));

        // stdin writer (raw frame mode)
        let mut tx = None;
        if cfg.capture.is_none() {
            let mut stdin = child.stdin.take().ok_or_else(|| anyhow::anyhow!("ffmpeg stdin"))?;
            let (t, rx) = sync_channel::<Vec<u8>>(2);
            tx = Some(t);
            let free = free.clone();
            std::thread::Builder::new().name("ffmpeg-stdin".into()).spawn(move || {
                while let Ok(buf) = rx.recv() {
                    if stdin.write_all(&buf).is_err() {
                        break;
                    }
                    let mut f = free.lock().unwrap();
                    if f.len() < 4 {
                        f.push(buf);
                    }
                }
            })?;
        }

        // RTP receive -> fragment -> UDP to iPhone
        {
            let stop = stop.clone();
            let metas = metas.clone();
            let cfg = cfg.clone();
            std::thread::Builder::new().name("rtp-fwd".into()).spawn(move || {
                let mut depack = Depacketizer::new();
                let mut base_ts: Option<u32> = None;
                let mut buf = vec![0u8; 4096];
                let mut out: Vec<u8> = Vec::with_capacity(2048);
                let mut bytes_acc = 0usize;
                let mut t0 = Instant::now();
                let mut frames_acc = 0u32;
                let step = 90_000 / FPS;
                while !stop.load(Ordering::Relaxed) {
                    let n = match rtp_sock.recv(&mut buf) {
                        Ok(n) => n,
                        Err(_) => continue, // timeout
                    };
                    let Some(au) = depack.push(&buf[..n]) else { continue };
                    let base = *base_ts.get_or_insert(au.rtp_ts);
                    let idx = au.rtp_ts.wrapping_sub(base) / step;

                    let (pose_ts, quat, created) = if cfg.capture.is_none() {
                        match metas.lock().unwrap()[(idx % 256) as usize] {
                            Some(m) => (m.pose_ts_us, m.quat, Some(m.created)),
                            None => (0, Quat::IDENTITY, None),
                        }
                    } else {
                        match shared.pose_delayed(cfg.pose_delay_ms) {
                            Some(p) => (p.ts_us, shared.apply_recenter(p.quat), None),
                            None => (0, Quat::IDENTITY, None),
                        }
                    };
                    let host_ms = created.map(|c| c.elapsed().as_secs_f32() * 1000.0).unwrap_or(0.0);

                    let client = *shared.client.lock().unwrap();
                    if let Some(client) = client {
                        let cnt = (au.data.len() + FRAG_PAYLOAD - 1) / FRAG_PAYLOAD;
                        for (i, chunk) in au.data.chunks(FRAG_PAYLOAD).enumerate() {
                            out.clear();
                            write_video_hdr(
                                &mut out,
                                &VideoHdr {
                                    keyframe: au.keyframe,
                                    frame_id: idx,
                                    frag_idx: i as u16,
                                    frag_cnt: cnt as u16,
                                    pose_ts_us: pose_ts,
                                    quat,
                                    fov_h_deg: cfg.fov_h,
                                    fov_v_deg: cfg.fov_v,
                                    host_ms,
                                },
                            );
                            out.extend_from_slice(chunk);
                            let _ = shared.socket.send_to(&out, client);
                        }
                    }

                    bytes_acc += au.data.len();
                    frames_acc += 1;
                    {
                        let mut s = shared.stats.lock().unwrap();
                        s.encode_ms = host_ms;
                        s.frame_kb = au.data.len() as f32 / 1024.0;
                        if t0.elapsed() >= Duration::from_secs(1) {
                            let dt = t0.elapsed().as_secs_f32();
                            s.mbps = bytes_acc as f32 * 8.0 / dt / 1e6;
                            s.fps = frames_acc as f32 / dt;
                            bytes_acc = 0;
                            frames_acc = 0;
                            t0 = Instant::now();
                        }
                    }
                }
            })?;
        }

        Ok(Encoder { child, tx, metas, free, frame_idx: 0, stop, kind: kind.to_string() })
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Hands one BGRA frame to ffmpeg. Returns false if the frame was dropped (encoder busy).
    pub fn submit(&mut self, frame: &[u8], meta: FrameMeta) -> bool {
        let Some(tx) = &self.tx else { return false };
        self.metas.lock().unwrap()[(self.frame_idx % 256) as usize] = Some(meta);
        let mut v = self.free.lock().unwrap().pop().unwrap_or_default();
        v.clear();
        v.extend_from_slice(frame);
        match tx.try_send(v) {
            Ok(()) => {
                self.frame_idx = self.frame_idx.wrapping_add(1);
                true
            }
            Err(TrySendError::Full(v)) => {
                self.free.lock().unwrap().push(v);
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.tx = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
