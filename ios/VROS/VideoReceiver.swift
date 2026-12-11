import CoreMedia
import Foundation
import VideoToolbox
import simd

struct EncodedFrame {
    var meta: VideoMeta
    var data: [UInt8] // Annex-B access unit
}

/// Reassembles fragmented H.264 access units sent by the host.
final class VideoReceiver {
    private struct Partial {
        var meta: VideoMeta
        var frags: [[UInt8]?]
        var got = 0
    }
    private var pending: [UInt32: Partial] = [:]
    private var lastDelivered: UInt32?
    var onFrame: ((EncodedFrame) -> Void)?
    private(set) var droppedFrames = 0

    func handle(_ pkt: [UInt8]) {
        guard pkt.count > Proto.videoHeader else { return }
        let r = ByteReader(b: pkt)
        guard r.u16(0) == Proto.magic, r.u8(2) == Proto.tVideo else { return }
        let id = r.u32(4)
        let idx = Int(r.u16(8)), cnt = Int(r.u16(10))
        guard cnt > 0, idx < cnt else { return }
        if let last = lastDelivered, id &- last > 0x8000_0000 || id == last { return } // old frame

        var p = pending[id] ?? Partial(
            meta: VideoMeta(frameId: id, keyframe: (r.u8(3) & 1) != 0, poseTs: r.u64(12), quat: r.quat(20),
                            fovH: r.f32(36), fovV: r.f32(40), hostMs: r.f32(44)),
            frags: [[UInt8]?](repeating: nil, count: cnt))
        guard idx < p.frags.count, p.frags[idx] == nil else { return }
        p.frags[idx] = Array(pkt[Proto.videoHeader...])
        p.got += 1
        if p.got == p.frags.count {
            pending[id] = nil
            var data: [UInt8] = []
            for f in p.frags { data.append(contentsOf: f!) }
            // anything older than this frame will never be shown
            for k in pending.keys where k &- id > 0x8000_0000 { pending[k] = nil; droppedFrames += 1 }
            lastDelivered = id
            onFrame?(EncodedFrame(meta: p.meta, data: data))
        } else {
            pending[id] = p
            if pending.count > 6, let oldest = pending.keys.min() { pending[oldest] = nil; droppedFrames += 1 }
        }
    }
}

/// Hardware H.264 decoding with VideoToolbox (Annex-B in, BGRA CVPixelBuffer out).
final class H264Decoder {
    private var session: VTDecompressionSession?
    private var format: CMVideoFormatDescription?
    private var sps: [UInt8]?
    private var pps: [UInt8]?
    var onDecoded: ((CVPixelBuffer, VideoMeta) -> Void)?

    /// Splits an Annex-B buffer into NAL units (without start codes).
    static func nalUnits(_ d: [UInt8]) -> [ArraySlice<UInt8>] {
        var starts: [(pos: Int, len: Int)] = []
        var i = 0
        let n = d.count
        while i + 3 <= n {
            if d[i] == 0, d[i + 1] == 0 {
                if d[i + 2] == 1 { starts.append((i, 3)); i += 3; continue }
                if i + 4 <= n, d[i + 2] == 0, d[i + 3] == 1 { starts.append((i, 4)); i += 4; continue }
            }
            i += 1
        }
        var out: [ArraySlice<UInt8>] = []
        for (k, s) in starts.enumerated() {
            let begin = s.pos + s.len
            let end = k + 1 < starts.count ? starts[k + 1].pos : n
            if end > begin { out.append(d[begin..<end]) }
        }
        return out
    }

    private func rebuildSession() {
        guard let sps = sps, let pps = pps else { return }
        var fmt: CMVideoFormatDescription?
        let st: OSStatus = sps.withUnsafeBufferPointer { sp in
            pps.withUnsafeBufferPointer { pp in
                let ptrs: [UnsafePointer<UInt8>] = [sp.baseAddress!, pp.baseAddress!]
                let sizes: [Int] = [sps.count, pps.count]
                return CMVideoFormatDescriptionCreateFromH264ParameterSets(
                    allocator: kCFAllocatorDefault, parameterSetCount: 2, parameterSetPointers: ptrs,
                    parameterSetSizes: sizes, nalUnitHeaderLength: 4, formatDescriptionOut: &fmt)
            }
        }
        guard st == noErr, let f = fmt else { return }
        if let old = format, CMFormatDescriptionEqual(old, otherFormatDescription: f) { return }
        if let s = session { VTDecompressionSessionInvalidate(s); session = nil }
        format = f
        let attrs: [String: Any] = [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
            kCVPixelBufferMetalCompatibilityKey as String: true,
            kCVPixelBufferIOSurfacePropertiesKey as String: [String: Any](),
        ]
        var s: VTDecompressionSession?
        let cs = VTDecompressionSessionCreate(allocator: kCFAllocatorDefault, formatDescription: f,
                                              decoderSpecification: nil, imageBufferAttributes: attrs as CFDictionary,
                                              outputCallback: nil, decompressionSessionOut: &s)
        if cs == noErr, let s = s {
            VTSessionSetProperty(s, key: kVTDecompressionPropertyKey_RealTime, value: kCFBooleanTrue)
            session = s
        }
    }

    func decode(_ frame: EncodedFrame) {
        var avcc: [UInt8] = []
        var sawSlice = false
        for nal in H264Decoder.nalUnits(frame.data) {
            guard let first = nal.first else { continue }
            switch first & 0x1f {
            case 7:
                let v = Array(nal)
                if v != sps { sps = v; format = nil }
            case 8:
                let v = Array(nal)
                if v != pps { pps = v; format = nil }
            case 1, 5:
                let len = UInt32(nal.count)
                avcc.append(contentsOf: [UInt8(len >> 24), UInt8((len >> 16) & 0xff), UInt8((len >> 8) & 0xff), UInt8(len & 0xff)])
                avcc.append(contentsOf: nal)
                sawSlice = true
            default: break
            }
        }
        if format == nil { rebuildSession() }
        guard sawSlice, let session = session, let format = format else { return }

        var block: CMBlockBuffer?
        let size = avcc.count
        let mem = UnsafeMutableRawPointer.allocate(byteCount: size, alignment: 1)
        avcc.withUnsafeBytes { mem.copyMemory(from: $0.baseAddress!, byteCount: size) }
        let bs = CMBlockBufferCreateWithMemoryBlock(
            allocator: kCFAllocatorDefault, memoryBlock: mem, blockLength: size, blockAllocator: kCFAllocatorNull,
            customBlockSource: nil, offsetToData: 0, dataLength: size, flags: 0, blockBufferOut: &block)
        guard bs == kCMBlockBufferNoErr, let blk = block else { mem.deallocate(); return }
        // Keep the memory alive as long as the block buffer: attach a deallocating source via a retained box.
        let box = Unmanaged.passRetained(MemBox(mem)).toOpaque()
        _ = box // released when decode completes (see below)

        var sample: CMSampleBuffer?
        var timing = CMSampleTimingInfo(duration: .invalid, presentationTimeStamp: .zero, decodeTimeStamp: .invalid)
        var sampleSize = size
        let ss = CMSampleBufferCreateReady(allocator: kCFAllocatorDefault, dataBuffer: blk, formatDescription: format,
                                           sampleCount: 1, sampleTimingEntryCount: 1, sampleTimingArray: &timing,
                                           sampleSizeEntryCount: 1, sampleSizeArray: &sampleSize, sampleBufferOut: &sample)
        guard ss == noErr, let sb = sample else { Unmanaged<MemBox>.fromOpaque(box).release(); return }

        let meta = frame.meta
        let flags: VTDecodeFrameFlags = [._EnableAsynchronousDecompression, ._1xRealTimePlayback]
        let rc = VTDecompressionSessionDecodeFrame(session, sampleBuffer: sb, flags: flags, infoFlagsOut: nil) { [weak self] status, _, image, _, _ in
            Unmanaged<MemBox>.fromOpaque(box).release()
            guard status == noErr, let image = image else { return }
            self?.onDecoded?(image, meta)
        }
        if rc != noErr { Unmanaged<MemBox>.fromOpaque(box).release() }
    }
}

/// Owns the raw memory handed to CMBlockBuffer (kCFAllocatorNull = CoreMedia will not free it).
private final class MemBox {
    let p: UnsafeMutableRawPointer
    init(_ p: UnsafeMutableRawPointer) { self.p = p }
    deinit { p.deallocate() }
}
