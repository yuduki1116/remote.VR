//! Minimal RTP/H.264 (RFC 6184) depacketizer: single NAL, STAP-A, FU-A -> Annex-B access units.
pub struct AccessUnit {
    pub rtp_ts: u32,
    pub data: Vec<u8>, // Annex-B (00 00 00 01 + NAL ...)
    pub keyframe: bool,
}

#[derive(Default)]
pub struct Depacketizer {
    cur: Vec<u8>,
    cur_ts: u32,
    has_cur: bool,
    keyframe: bool,
    fu_open: bool,
}

const SC: [u8; 4] = [0, 0, 0, 1];

impl Depacketizer {
    pub fn new() -> Self {
        Self::default()
    }

    fn note_nal(&mut self, nal_type: u8) {
        if nal_type == 5 {
            self.keyframe = true;
        }
    }

    /// Feed one RTP packet. Returns a finished access unit when the marker bit is seen.
    pub fn push(&mut self, pkt: &[u8]) -> Option<AccessUnit> {
        if pkt.len() < 13 || (pkt[0] >> 6) != 2 {
            return None;
        }
        let cc = (pkt[0] & 0x0f) as usize;
        let ext = pkt[0] & 0x10 != 0;
        let marker = pkt[1] & 0x80 != 0;
        let ts = u32::from_be_bytes([pkt[4], pkt[5], pkt[6], pkt[7]]);
        let mut off = 12 + cc * 4;
        if ext {
            if pkt.len() < off + 4 {
                return None;
            }
            let words = u16::from_be_bytes([pkt[off + 2], pkt[off + 3]]) as usize;
            off += 4 + words * 4;
        }
        if pkt.len() <= off {
            return None;
        }
        let pl = &pkt[off..];

        if self.has_cur && ts != self.cur_ts {
            // previous AU was never terminated by a marker (packet loss): drop it
            self.cur.clear();
            self.keyframe = false;
            self.fu_open = false;
        }
        self.cur_ts = ts;
        self.has_cur = true;

        let nal_type = pl[0] & 0x1f;
        match nal_type {
            1..=23 => {
                self.note_nal(nal_type);
                self.cur.extend_from_slice(&SC);
                self.cur.extend_from_slice(pl);
            }
            24 => {
                // STAP-A: [hdr][size16][nal]...
                let mut i = 1;
                while i + 2 <= pl.len() {
                    let sz = u16::from_be_bytes([pl[i], pl[i + 1]]) as usize;
                    i += 2;
                    if i + sz > pl.len() || sz == 0 {
                        break;
                    }
                    self.note_nal(pl[i] & 0x1f);
                    self.cur.extend_from_slice(&SC);
                    self.cur.extend_from_slice(&pl[i..i + sz]);
                    i += sz;
                }
            }
            28 => {
                if pl.len() < 3 {
                    return None;
                }
                let fu_hdr = pl[1];
                let start = fu_hdr & 0x80 != 0;
                let end = fu_hdr & 0x40 != 0;
                if start {
                    let orig = (pl[0] & 0xe0) | (fu_hdr & 0x1f);
                    self.note_nal(fu_hdr & 0x1f);
                    self.cur.extend_from_slice(&SC);
                    self.cur.push(orig);
                    self.fu_open = true;
                } else if !self.fu_open {
                    return None; // lost start fragment
                }
                self.cur.extend_from_slice(&pl[2..]);
                if end {
                    self.fu_open = false;
                }
            }
            _ => {}
        }

        if marker {
            let data = std::mem::take(&mut self.cur);
            let key = self.keyframe;
            self.keyframe = false;
            self.has_cur = false;
            self.fu_open = false;
            if data.is_empty() {
                return None;
            }
            return Some(AccessUnit { rtp_ts: ts, data, keyframe: key });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rtp(ts: u32, marker: bool, payload: &[u8]) -> Vec<u8> {
        let mut v = vec![0x80, if marker { 0xe0 } else { 0x60 }, 0, 1];
        v.extend_from_slice(&ts.to_be_bytes());
        v.extend_from_slice(&[0, 0, 0, 1]);
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn stap_and_fua() {
        let mut d = Depacketizer::new();
        // STAP-A with SPS(7) + PPS(8)
        let stap = [24u8, 0, 2, 0x67, 1, 0, 2, 0x68, 2];
        assert!(d.push(&rtp(100, false, &stap)).is_none());
        // FU-A: IDR slice split in two
        let fu1 = [0x7c, 0x85, 9, 9];
        let fu2 = [0x7c, 0x45, 8];
        assert!(d.push(&rtp(100, false, &fu1)).is_none());
        let au = d.push(&rtp(100, true, &fu2)).unwrap();
        assert!(au.keyframe);
        assert_eq!(
            au.data,
            vec![0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x68, 2, 0, 0, 0, 1, 0x65, 9, 9, 8]
        );
    }
}
