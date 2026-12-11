#!/usr/bin/env python3
"""疑似iPhoneクライアント: 姿勢とカメラ映像をホストへ送り、返ってきたH.264を検証する。
使い方: python3 test_client.py <ホストIP> [ポート] [秒数] [--out out.h264]
"""
import io, math, socket, struct, sys, time

MAGIC = 0x5652
host = sys.argv[1] if len(sys.argv) > 1 else "127.0.0.1"
port = int(sys.argv[2]) if len(sys.argv) > 2 else 9000
secs = float(sys.argv[3]) if len(sys.argv) > 3 else 6.0
out_path = sys.argv[sys.argv.index("--out") + 1] if "--out" in sys.argv else "/tmp/vros_test.h264"
send_cam = "--no-cam" not in sys.argv

sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
sock.bind(("0.0.0.0", 0))
sock.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4 << 20)
sock.setblocking(False)
dst = (host, port)

def now_us():
    return int(time.monotonic() * 1e6)

def pose_pkt(seq, yaw):
    q = (0.0, math.sin(yaw / 2), 0.0, math.cos(yaw / 2))
    return struct.pack("<HBBIQ4f", MAGIC, 1, 0, seq, now_us(), *q)

def make_jpeg(i):
    from PIL import Image, ImageDraw
    im = Image.new("RGB", (640, 360), (30, 90, 160))
    d = ImageDraw.Draw(im)
    d.rectangle((40 + (i * 7) % 400, 80, 200 + (i * 7) % 400, 260), fill=(240, 180, 40))
    d.text((20, 20), f"CAMERA {i}", fill=(255, 255, 255))
    b = io.BytesIO()
    im.save(b, "JPEG", quality=70)
    return b.getvalue()

def cam_pkts(fid, jpeg):
    chunks = [jpeg[i:i + 1200] for i in range(0, len(jpeg), 1200)]
    out = []
    for idx, c in enumerate(chunks):
        hdr = struct.pack("<HBBIQHH4fHHf", MAGIC, 2, 0, fid, now_us(), idx, len(chunks), 0, 0, 0, 1, 640, 360, 63.0)
        out.append(hdr + c)
    return out

frames = {}          # frame_id -> {idx: bytes}
meta = {}
done = []            # (frame_id, bytes, key, latency_ms, host_ms)
t0 = time.time()
seq = 0
cam_id = 0
next_pose = t0
next_cam = t0
lat = []
bad = 0
while time.time() - t0 < secs:
    now = time.time()
    if now >= next_pose:
        sock.sendto(pose_pkt(seq, 0.3 * math.sin(now - t0)), dst)
        seq += 1
        next_pose += 0.01
    if send_cam and now >= next_cam:
        for p in cam_pkts(cam_id, make_jpeg(cam_id)):
            sock.sendto(p, dst)
        cam_id += 1
        next_cam += 1 / 15
    try:
        while True:
            d, _ = sock.recvfrom(4096)
            if len(d) < 48 or struct.unpack_from("<H", d, 0)[0] != MAGIC or d[2] != 3:
                continue
            key = d[3] & 1
            fid, fi, fc, pts = struct.unpack_from("<IHHQ", d, 4)
            host_ms = struct.unpack_from("<f", d, 44)[0]
            fr = frames.setdefault(fid, {})
            fr[fi] = d[48:]
            meta[fid] = (key, pts, host_ms)
            if len(fr) == fc:
                data = b"".join(fr[i] for i in range(fc))
                k, p, h = meta[fid]
                latency = (now_us() - p) / 1000.0 if p else -1
                done.append((fid, data, k, latency, h))
                if latency > 0:
                    lat.append(latency)
                del frames[fid]
            for old in [f for f in frames if f < fid - 8]:
                del frames[old]; bad += 1
    except BlockingIOError:
        pass
    time.sleep(0.0005)

with open(out_path, "wb") as f:
    for fid, data, key, l, h in done:
        f.write(data)
print(f"受信フレーム: {len(done)}  欠落: {bad}  キーフレーム: {sum(1 for d in done if d[2])}")
if done:
    print(f"平均フレームサイズ: {sum(len(d[1]) for d in done)/len(done)/1024:.1f} KB  fps: {len(done)/secs:.1f}")
    ids = [d[0] for d in done]
    print(f"frame_id 範囲: {ids[0]} .. {ids[-1]}")
if lat:
    lat.sort()
    print(f"姿勢→映像 往復遅延(ms): 中央値 {lat[len(lat)//2]:.1f}  最小 {lat[0]:.1f}  p95 {lat[int(len(lat)*0.95)]:.1f}")
print("出力:", out_path)
