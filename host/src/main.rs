mod apps;
mod encoder;
mod gamepad;
mod net;
mod proto;
mod render;
mod rtp;
mod state;
mod ui;

use encoder::{Encoder, EncoderCfg, FrameMeta};
use glam::Quat;
use render::{fov_v_deg, Renderer, SceneParams, PANEL_H, PANEL_PPP, PANEL_W};
use state::*;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use ui::UiState;

fn arg_val(args: &[String], key: &str) -> Option<String> {
    args.iter().position(|a| a == key).and_then(|i| args.get(i + 1).cloned())
}

fn lan_ip() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("8.8.8.8:80")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "(不明)".into())
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mut settings = Settings::load();
    if let Some(v) = arg_val(&args, "--encoder") {
        settings.encoder = v;
    }
    if let Some(v) = arg_val(&args, "--bitrate").and_then(|v| v.parse().ok()) {
        settings.bitrate_mbps = v;
    }
    if let Some(v) = arg_val(&args, "--port").and_then(|v| v.parse().ok()) {
        settings.port = v;
    }
    let dump = arg_val(&args, "--dump-frame");
    let no_encode = args.iter().any(|a| a == "--no-encode");

    let running = Arc::new(AtomicBool::new(true));
    {
        let r = running.clone();
        let _ = ctrlc::set_handler(move || r.store(false, Ordering::SeqCst));
    }

    let sock = UdpSocket::bind(("0.0.0.0", settings.port))?;
    let shared = Shared::new(sock);
    shared.steamvr.store(settings.steamvr_mode, Ordering::Relaxed);
    net::spawn(shared.clone())?;
    println!("==== VROS host v3 ====");
    println!("iPhoneアプリのIP欄に  {}  を入力してください (UDP {})", lan_ip(), settings.port);

    let mut renderer = Renderer::new()?;
    println!("[gpu] {}", renderer.adapter_name);
    let ctx = egui::Context::default();
    ui::setup(&ctx);
    let mut ui = UiState::new(settings.clone(), apps::load());
    if let Some(p) = arg_val(&args, "--page") {
        ui.page = match p.as_str() {
            "library" => ui::Page::Library,
            "settings" => ui::Page::Settings,
            "status" => ui::Page::Status,
            _ => ui::Page::Home,
        };
    }
    let mut pad = gamepad::Gamepad::new();

    let mut encoder: Option<Encoder> = None;
    let mut pending: Option<Receiver<anyhow::Result<Encoder>>> = None;
    let mut last_try = Instant::now() - Duration::from_secs(10);
    let mut restart = false;

    let t_start = Instant::now();
    let frame_dt = Duration::from_micros(16_667);
    let mut next_tick = Instant::now();
    let mut last_loop = Instant::now();
    let mut frames = 0u32;
    let mut snapshot: Option<Vec<u8>> = None;
    let (mut render_ms, mut readback_ms) = (0.0f32, 0.0f32);

    while running.load(Ordering::SeqCst) {
        // ---- pacing (60 Hz) ----
        next_tick += frame_dt;
        let now = Instant::now();
        if next_tick > now {
            let wait = next_tick - now;
            if wait > Duration::from_millis(2) {
                std::thread::sleep(wait - Duration::from_millis(1));
            }
            while Instant::now() < next_tick {
                std::hint::spin_loop();
            }
        } else if now - next_tick > frame_dt * 3 {
            next_tick = now;
        }
        let dt = last_loop.elapsed().as_secs_f32().min(0.1);
        last_loop = Instant::now();

        let client = *shared.client.lock().unwrap();
        let connected = client.is_some();

        // ---- gamepad -> UI events ----
        let pf = pad.poll();
        let ex = |v: f32| v * v.abs();
        let screen = egui::vec2(PANEL_W as f32 / PANEL_PPP, PANEL_H as f32 / PANEL_PPP);
        ui.cursor.x = (ui.cursor.x + ex(pf.lx) * 950.0 * dt).clamp(0.0, screen.x);
        ui.cursor.y = (ui.cursor.y - ex(pf.ly) * 950.0 * dt).clamp(0.0, screen.y);
        let mut events = vec![egui::Event::PointerMoved(ui.cursor)];
        if pf.a_pressed {
            events.push(egui::Event::PointerButton {
                pos: ui.cursor,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
        }
        if pf.a_released {
            events.push(egui::Event::PointerButton {
                pos: ui.cursor,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
        }
        if pf.ry != 0.0 {
            events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, pf.ry * 28.0),
                modifiers: egui::Modifiers::NONE,
            });
        }
        if pf.b_pressed {
            ui.page = ui::Page::Home;
        }
        if pf.lb_pressed {
            ui.cycle_page(-1);
        }
        if pf.rb_pressed {
            ui.cycle_page(1);
        }
        let mut acts = ui::Actions::default();
        if pf.y_pressed {
            ui.settings.passthrough = !ui.settings.passthrough;
            acts.settings_changed = true;
        }
        if pf.start_pressed {
            acts.recenter = true;
            ui.toast("正面を合わせました");
        }
        if pf.back_pressed {
            acts.toggle_steamvr = true;
        }

        // ---- run UI ----
        let st = {
            let mut s = shared.stats.lock().unwrap();
            s.render_ms = render_ms;
            s.readback_ms = readback_ms;
            if let Some((_, at)) = shared.latest_pose() {
                s.pose_age_ms = at.elapsed().as_secs_f32() * 1000.0;
            }
            s.clone()
        };
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
            time: Some(t_start.elapsed().as_secs_f64()),
            events,
            ..Default::default()
        };
        let mut a2 = ui::Actions::default();
        let out = ctx.run(raw, |c| {
            a2 = ui.draw(c, &st, client.map(|c| c.to_string()), pf.connected);
        });
        acts.recenter |= a2.recenter;
        acts.restart_encoder |= a2.restart_encoder;
        acts.toggle_steamvr |= a2.toggle_steamvr;
        acts.settings_changed |= a2.settings_changed;
        if a2.launch.is_some() {
            acts.launch = a2.launch;
        }
        renderer.render_panel(&ctx, out);

        // ---- actions ----
        if acts.recenter {
            shared.recenter_now();
        }
        if let Some(i) = acts.launch {
            if let Some(app) = ui.apps.get(i) {
                match apps::launch(app) {
                    Ok(()) => ui.toast(format!("{} を起動しています", app.name)),
                    Err(e) => ui.toast(e),
                }
            }
        }
        if acts.toggle_steamvr {
            ui.settings.steamvr_mode = !ui.settings.steamvr_mode;
            shared.steamvr.store(ui.settings.steamvr_mode, Ordering::Relaxed);
            ui.toast(if ui.settings.steamvr_mode { "SteamVRモードにしました" } else { "ホームに戻しました" });
            acts.settings_changed = true;
            acts.restart_encoder = true;
        }
        if acts.settings_changed {
            ui.settings.save();
        }
        if acts.restart_encoder {
            restart = true;
        }

        // ---- encoder lifecycle ----
        if let Some(rx) = &pending {
            if let Ok(r) = rx.try_recv() {
                pending = None;
                match r {
                    Ok(e) => encoder = Some(e),
                    Err(e) => {
                        eprintln!("[enc] 開始できませんでした: {e}");
                        ui.toast("エンコーダーを開始できませんでした。ffmpegを確認してください");
                    }
                }
            }
        }
        if let Some(e) = encoder.as_mut() {
            if !e.is_alive() {
                eprintln!("[enc] ffmpegが終了しました。再起動します");
                encoder = None;
            }
        }
        if restart && pending.is_none() {
            encoder = None;
            last_try = Instant::now() - Duration::from_secs(10);
            restart = false;
        }
        if connected && encoder.is_none() && pending.is_none() && !no_encode && last_try.elapsed() > Duration::from_secs(3) {
            last_try = Instant::now();
            let s = &ui.settings;
            let cfg = EncoderCfg {
                kind: s.encoder.clone(),
                bitrate_mbps: s.bitrate_mbps,
                rtp_port: 5004,
                ffmpeg: encoder::find_ffmpeg(),
                capture: if s.steamvr_mode { Some((s.capture_x, s.capture_y)) } else { None },
                fov_h: s.fov_h_deg,
                fov_v: fov_v_deg(s.fov_h_deg),
                pose_delay_ms: s.capture_pose_delay_ms,
            };
            let (tx, rx) = channel();
            let sh = shared.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Encoder::start(cfg, sh));
            });
            pending = Some(rx);
        }

        // ---- scene render + encode ----
        let want_frame = (connected && !ui.settings.steamvr_mode) || dump.is_some();
        if want_frame {
            let s = ui.settings.clone();
            let (pose_ts, q) = match shared.latest_pose() {
                Some((p, _)) => (p.ts_us, shared.apply_recenter(p.quat)),
                None => (0, Quat::IDENTITY),
            };
            let cam = shared.cam.lock().unwrap().clone();
            let cam_quat = cam.as_ref().map(|c| shared.apply_recenter(c.quat)).unwrap_or(Quat::IDENTITY);
            let params = SceneParams {
                q_head: q,
                ipd_m: s.ipd_mm / 1000.0,
                fov_h_deg: s.fov_h_deg,
                panel_dist: s.panel_dist,
                panel_width: s.panel_width,
                panel_y: s.panel_y,
                passthrough: s.passthrough,
                passthrough_dist: s.passthrough_dist,
                cam,
                cam_quat,
            };
            let meta = FrameMeta {
                pose_ts_us: pose_ts,
                quat: q,
                fov_h: s.fov_h_deg,
                fov_v: fov_v_deg(s.fov_h_deg),
                created: Instant::now(),
            };
            let want_snap = dump.is_some() && frames == 20;
            let (rm, bm) = renderer.render_frame(&params, |bytes| {
                if let Some(e) = encoder.as_mut() {
                    e.submit(bytes, meta);
                }
                if want_snap {
                    snapshot = Some(bytes.to_vec());
                }
            });
            render_ms = render_ms * 0.9 + rm * 0.1;
            readback_ms = readback_ms * 0.9 + bm * 0.1;
        } else if !connected {
            std::thread::sleep(Duration::from_millis(40));
        }

        frames += 1;
        if let (Some(path), Some(bgra)) = (&dump, &snapshot) {
            let mut rgba = bgra.clone();
            for px in rgba.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            image::save_buffer(path, &rgba, FRAME_W, FRAME_H, image::ColorType::Rgba8)?;
            println!("[dump] {path}");
            break;
        }
    }
    drop(encoder);
    Ok(())
}
