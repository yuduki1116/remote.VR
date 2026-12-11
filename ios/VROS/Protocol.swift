import Foundation
import simd

/// VROS wire protocol (UDP, little endian). Mirrors host/src/proto.rs.
enum Proto {
    static let magic: UInt16 = 0x5652
    static let tPose: UInt8 = 1
    static let tCam: UInt8 = 2
    static let tVideo: UInt8 = 3
    static let fragPayload = 1200
    static let videoHeader = 48
}

struct ByteWriter {
    var bytes: [UInt8] = []
    init(capacity: Int = 64) { bytes.reserveCapacity(capacity) }
    mutating func u8(_ v: UInt8) { bytes.append(v) }
    mutating func u16(_ v: UInt16) { bytes.append(UInt8(v & 0xff)); bytes.append(UInt8(v >> 8)) }
    mutating func u32(_ v: UInt32) { for i in 0..<4 { bytes.append(UInt8((v >> (8 * UInt32(i))) & 0xff)) } }
    mutating func u64(_ v: UInt64) { for i in 0..<8 { bytes.append(UInt8((v >> (8 * UInt64(i))) & 0xff)) } }
    mutating func f32(_ v: Float) { u32(v.bitPattern) }
    mutating func raw(_ d: ArraySlice<UInt8>) { bytes.append(contentsOf: d) }
}

struct ByteReader {
    let b: [UInt8]
    func u8(_ o: Int) -> UInt8 { b[o] }
    func u16(_ o: Int) -> UInt16 { UInt16(b[o]) | (UInt16(b[o + 1]) << 8) }
    func u32(_ o: Int) -> UInt32 {
        UInt32(b[o]) | (UInt32(b[o + 1]) << 8) | (UInt32(b[o + 2]) << 16) | (UInt32(b[o + 3]) << 24)
    }
    func u64(_ o: Int) -> UInt64 {
        var v: UInt64 = 0
        for i in 0..<8 { v |= UInt64(b[o + i]) << (8 * UInt64(i)) }
        return v
    }
    func f32(_ o: Int) -> Float { Float(bitPattern: u32(o)) }
    func quat(_ o: Int) -> simd_quatf {
        simd_quatf(ix: f32(o), iy: f32(o + 4), iz: f32(o + 8), r: f32(o + 12))
    }
}

/// Monotonic client clock in microseconds (echoed back by the host to measure latency).
func nowMicros() -> UInt64 {
    UInt64(ProcessInfo.processInfo.systemUptime * 1_000_000)
}

func makePosePacket(seq: UInt32, ts: UInt64, q: simd_quatf) -> [UInt8] {
    var w = ByteWriter(capacity: 32)
    w.u16(Proto.magic); w.u8(Proto.tPose); w.u8(0)
    w.u32(seq); w.u64(ts)
    w.f32(q.imag.x); w.f32(q.imag.y); w.f32(q.imag.z); w.f32(q.real)
    return w.bytes
}

/// One camera JPEG split into UDP datagrams.
func makeCameraPackets(frameId: UInt32, ts: UInt64, q: simd_quatf, width: UInt16, height: UInt16, fovDeg: Float, jpeg: [UInt8]) -> [[UInt8]] {
    let count = max(1, (jpeg.count + Proto.fragPayload - 1) / Proto.fragPayload)
    var out: [[UInt8]] = []
    out.reserveCapacity(count)
    for i in 0..<count {
        let s = i * Proto.fragPayload
        let e = min(jpeg.count, s + Proto.fragPayload)
        var w = ByteWriter(capacity: 44 + (e - s))
        w.u16(Proto.magic); w.u8(Proto.tCam); w.u8(0)
        w.u32(frameId); w.u64(ts)
        w.u16(UInt16(i)); w.u16(UInt16(count))
        w.f32(q.imag.x); w.f32(q.imag.y); w.f32(q.imag.z); w.f32(q.real)
        w.u16(width); w.u16(height); w.f32(fovDeg)
        w.raw(jpeg[s..<e])
        out.append(w.bytes)
    }
    return out
}

struct VideoMeta {
    var frameId: UInt32
    var keyframe: Bool
    var poseTs: UInt64
    var quat: simd_quatf
    var fovH: Float
    var fovV: Float
    var hostMs: Float
}
