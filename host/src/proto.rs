//! VROS wire protocol (UDP, little endian). See ../../PROTOCOL.md
use glam::Quat;

pub const MAGIC: u16 = 0x5652; // "VR"
pub const T_POSE: u8 = 1; // iPhone -> PC
pub const T_CAM: u8 = 2; // iPhone -> PC (JPEG fragments)
pub const T_VIDEO: u8 = 3; // PC -> iPhone (H.264 Annex-B fragments)

pub const POSE_LEN: usize = 32;
pub const CAM_HDR: usize = 44;
pub const VIDEO_HDR: usize = 48;
pub const FRAG_PAYLOAD: usize = 1200;

fn f32_at(b: &[u8], o: usize) -> f32 {
    f32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn quat_at(b: &[u8], o: usize) -> Quat {
    let q = Quat::from_xyzw(f32_at(b, o), f32_at(b, o + 4), f32_at(b, o + 8), f32_at(b, o + 12));
    if q.length_squared() < 1e-6 { Quat::IDENTITY } else { q.normalize() }
}

pub fn packet_type(b: &[u8]) -> Option<u8> {
    if b.len() < 4 || u16_at(b, 0) != MAGIC {
        return None;
    }
    Some(b[2])
}

#[derive(Debug, Clone, Copy)]
pub struct Pose {
    pub seq: u32,
    pub ts_us: u64,
    pub quat: Quat,
}

pub fn parse_pose(b: &[u8]) -> Option<Pose> {
    if b.len() < POSE_LEN || packet_type(b)? != T_POSE {
        return None;
    }
    Some(Pose { seq: u32_at(b, 4), ts_us: u64_at(b, 8), quat: quat_at(b, 16) })
}

#[derive(Debug, Clone, Copy)]
pub struct CamHdr {
    pub frame_id: u32,
    pub ts_us: u64,
    pub frag_idx: u16,
    pub frag_cnt: u16,
    pub quat: Quat,
    pub width: u16,
    pub height: u16,
    pub fov_deg: f32,
}

pub fn parse_cam(b: &[u8]) -> Option<(CamHdr, &[u8])> {
    if b.len() < CAM_HDR || packet_type(b)? != T_CAM {
        return None;
    }
    let h = CamHdr {
        frame_id: u32_at(b, 4),
        ts_us: u64_at(b, 8),
        frag_idx: u16_at(b, 16),
        frag_cnt: u16_at(b, 18),
        quat: quat_at(b, 20),
        width: u16_at(b, 36),
        height: u16_at(b, 38),
        fov_deg: f32_at(b, 40),
    };
    if h.frag_cnt == 0 || h.frag_idx >= h.frag_cnt {
        return None;
    }
    Some((h, &b[CAM_HDR..]))
}

#[derive(Debug, Clone, Copy)]
pub struct VideoHdr {
    pub keyframe: bool,
    pub frame_id: u32,
    pub frag_idx: u16,
    pub frag_cnt: u16,
    pub pose_ts_us: u64,
    pub quat: Quat,
    pub fov_h_deg: f32,
    pub fov_v_deg: f32,
    pub host_ms: f32,
}

pub fn write_video_hdr(out: &mut Vec<u8>, h: &VideoHdr) {
    out.extend_from_slice(&MAGIC.to_le_bytes());
    out.push(T_VIDEO);
    out.push(h.keyframe as u8);
    out.extend_from_slice(&h.frame_id.to_le_bytes());
    out.extend_from_slice(&h.frag_idx.to_le_bytes());
    out.extend_from_slice(&h.frag_cnt.to_le_bytes());
    out.extend_from_slice(&h.pose_ts_us.to_le_bytes());
    for v in [h.quat.x, h.quat.y, h.quat.z, h.quat.w, h.fov_h_deg, h.fov_v_deg, h.host_ms] {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

/// Used by the test client / unit tests.
#[allow(dead_code)]
pub fn parse_video(b: &[u8]) -> Option<(VideoHdr, &[u8])> {
    if b.len() < VIDEO_HDR || packet_type(b)? != T_VIDEO {
        return None;
    }
    Some((
        VideoHdr {
            keyframe: b[3] & 1 != 0,
            frame_id: u32_at(b, 4),
            frag_idx: u16_at(b, 8),
            frag_cnt: u16_at(b, 10),
            pose_ts_us: u64_at(b, 12),
            quat: quat_at(b, 20),
            fov_h_deg: f32_at(b, 36),
            fov_v_deg: f32_at(b, 40),
            host_ms: f32_at(b, 44),
        },
        &b[VIDEO_HDR..],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_roundtrip() {
        let h = VideoHdr {
            keyframe: true,
            frame_id: 7,
            frag_idx: 1,
            frag_cnt: 3,
            pose_ts_us: 123456,
            quat: Quat::from_rotation_y(0.5),
            fov_h_deg: 100.0,
            fov_v_deg: 108.0,
            host_ms: 4.5,
        };
        let mut v = Vec::new();
        write_video_hdr(&mut v, &h);
        assert_eq!(v.len(), VIDEO_HDR);
        v.extend_from_slice(b"abc");
        let (p, pl) = parse_video(&v).unwrap();
        assert_eq!(p.frame_id, 7);
        assert_eq!(p.frag_cnt, 3);
        assert!(p.keyframe);
        assert_eq!(pl, b"abc");
    }
}
