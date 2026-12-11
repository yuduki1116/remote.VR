use crate::proto::*;
use crate::state::*;
use std::collections::HashMap;
use std::net::UdpSocket;
use std::sync::atomic::Ordering;
use std::sync::mpsc::sync_channel;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct PartialJpeg {
    hdr: CamHdr,
    frags: Vec<Option<Vec<u8>>>,
    got: usize,
}

/// Starts the UDP receive thread (pose + camera) and the camera JPEG decode thread.
pub fn spawn(shared: Arc<Shared>) -> anyhow::Result<()> {
    let sock = shared.socket.try_clone()?;
    let (jtx, jrx) = sync_channel::<(CamHdr, Vec<u8>)>(2);

    // JPEG decoder thread
    {
        let shared = shared.clone();
        std::thread::Builder::new().name("cam-decode".into()).spawn(move || {
            let mut n = 0u32;
            let mut t0 = Instant::now();
            while let Ok((hdr, bytes)) = jrx.recv() {
                match image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg) {
                    Ok(img) => {
                        let rgba = img.to_rgba8();
                        let (w, h) = rgba.dimensions();
                        let frame = CamFrame {
                            seq: hdr.frame_id,
                            width: w,
                            height: h,
                            rgba: rgba.into_raw(),
                            quat: hdr.quat,
                            fov_deg: if hdr.fov_deg > 1.0 { hdr.fov_deg } else { 63.0 },
                        };
                        *shared.cam.lock().unwrap() = Some(Arc::new(frame));
                        n += 1;
                    }
                    Err(e) => eprintln!("[cam] jpeg decode failed: {e}"),
                }
                if t0.elapsed() >= Duration::from_secs(1) {
                    shared.stats.lock().unwrap().cam_fps = n as f32 / t0.elapsed().as_secs_f32();
                    n = 0;
                    t0 = Instant::now();
                }
            }
        })?;
    }

    // UDP receive thread
    std::thread::Builder::new().name("net-rx".into()).spawn(move || {
        let driver_sock = UdpSocket::bind("127.0.0.1:0").ok();
        let mut buf = vec![0u8; 2048];
        let mut partial: HashMap<u32, PartialJpeg> = HashMap::new();
        let mut pose_count = 0u32;
        let mut pose_t0 = Instant::now();
        loop {
            let (n, from) = match sock.recv_from(&mut buf) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("[net] recv error: {e}");
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
            };
            let pkt = &buf[..n];
            match packet_type(pkt) {
                Some(T_POSE) => {
                    if let Some(p) = parse_pose(pkt) {
                        let now = Instant::now();
                        {
                            let mut c = shared.client.lock().unwrap();
                            if *c != Some(from) {
                                println!("[net] iPhone connected: {from}");
                                *c = Some(from);
                            }
                        }
                        {
                            let mut h = shared.history.lock().unwrap();
                            h.push_back((now, p));
                            while h.len() > 256 {
                                h.pop_front();
                            }
                        }
                        *shared.pose.lock().unwrap() = Some(PoseState { pose: p, at: now });
                        pose_count += 1;
                        if pose_t0.elapsed() >= Duration::from_secs(1) {
                            shared.stats.lock().unwrap().pose_hz = pose_count as f32 / pose_t0.elapsed().as_secs_f32();
                            pose_count = 0;
                            pose_t0 = Instant::now();
                        }
                        if shared.steamvr.load(Ordering::Relaxed) {
                            if let Some(ds) = &driver_sock {
                                let q = shared.apply_recenter(p.quat);
                                let mut out = Vec::with_capacity(20);
                                out.extend_from_slice(b"VRDP");
                                for v in [q.x, q.y, q.z, q.w] {
                                    out.extend_from_slice(&v.to_le_bytes());
                                }
                                let _ = ds.send_to(&out, "127.0.0.1:9100");
                            }
                        }
                    }
                }
                Some(T_CAM) => {
                    if let Some((h, payload)) = parse_cam(pkt) {
                        let e = partial.entry(h.frame_id).or_insert_with(|| PartialJpeg {
                            hdr: h,
                            frags: vec![None; h.frag_cnt as usize],
                            got: 0,
                        });
                        if (h.frag_idx as usize) < e.frags.len() && e.frags[h.frag_idx as usize].is_none() {
                            e.frags[h.frag_idx as usize] = Some(payload.to_vec());
                            e.got += 1;
                        }
                        if e.got == e.frags.len() {
                            let e = partial.remove(&h.frame_id).unwrap();
                            let mut bytes = Vec::new();
                            for f in e.frags.into_iter().flatten() {
                                bytes.extend_from_slice(&f);
                            }
                            let _ = jtx.try_send((e.hdr, bytes));
                            // forget older partial frames
                            partial.retain(|id, _| id.wrapping_sub(h.frame_id) < 0x8000_0000);
                        }
                        if partial.len() > 8 {
                            let min = *partial.keys().min().unwrap();
                            partial.remove(&min);
                        }
                    }
                }
                _ => {}
            }
        }
    })?;
    Ok(())
}
