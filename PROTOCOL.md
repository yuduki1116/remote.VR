# VROS 通信プロトコル (UDP / リトルエンディアン)

PCは UDP 9000 で待ち受け、最初に届いた姿勢パケットの送信元へ映像を返します。

| 種別 | 向き | 内容 |
|---|---|---|
| 1 POSE | iPhone→PC | magic(2)=0x5652, type, flags, seq(4), ts_us(8), quat xyzw(16) = 32B |
| 2 CAM | iPhone→PC | 共通ヘッダ4B, frame_id(4), ts_us(8), frag_idx(2), frag_cnt(2), quat(16), w(2), h(2), fov_deg(4), JPEG断片(最大1200B) = 44B+ |
| 3 VIDEO | PC→iPhone | 共通ヘッダ4B(flags bit0=キーフレーム), frame_id(4), frag_idx(2), frag_cnt(2), pose_ts_us(8), quat(16), fov_h(4), fov_v(4), host_ms(4), H.264 Annex-B断片(最大1200B) = 48B+ |

- 姿勢は OpenVR 座標系 (右手系, +Y上, -Z前) の頭の向き。
- `pose_ts_us` は映像の描画に使った姿勢の iPhone 側タイムスタンプ(往復遅延の計測に使います)。
- `quat` は映像を描画した姿勢で、iPhone側タイムワープの基準になります。
- SteamVRモード時、PCは `127.0.0.1:9100` のドライバーへ `"VRDP" + quat xyzw(float×4)` を送ります。
