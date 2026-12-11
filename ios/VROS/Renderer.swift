import CoreVideo
import Metal
import MetalKit
import QuartzCore
import simd

struct LensSettings {
    var k1: Float = 0.22
    var k2: Float = 0.24
    var displayHalfFovV: Float = 1.0 // tan of the vertical half field of view of the lens+screen
    var ipdShift: Float = 0.0        // lens centre shift in ndc (+ = towards the nose)
}

private struct Uniforms {
    var rot: simd_float3x3
    var tanDispV: Float
    var k1: Float
    var k2: Float
    var tanRenderH: Float
    var tanRenderV: Float
    var offX: Float
    var offY: Float
    var eye: Float
    var aspect: Float
    var pad: Float = 0
}

/// Draws the latest decoded SBS frame twice (one pass per eye) with timewarp and lens distortion.
final class VRRenderer: NSObject, MTKViewDelegate {
    let device: MTLDevice
    private let queue: MTLCommandQueue
    private let pipeline: MTLRenderPipelineState
    private let idlePipeline: MTLRenderPipelineState
    private var cache: CVMetalTextureCache?
    private let lock = NSLock()
    private var frame: (pb: CVPixelBuffer, meta: VideoMeta)?
    private var frameIsNew = false

    var lens = LensSettings()
    var currentPose: (() -> simd_quatf)?
    var onStats: ((String) -> Void)?

    // stats
    private var shown = 0
    private var statT0 = CACurrentMediaTime()
    private var lastLatencyMs: Double = 0
    private var lastHostMs: Float = 0

    init?(view: MTKView) {
        guard let dev = MTLCreateSystemDefaultDevice(), let q = dev.makeCommandQueue(),
              let lib = dev.makeDefaultLibrary() else { return nil }
        device = dev
        queue = q
        view.device = dev
        view.colorPixelFormat = .bgra8Unorm
        view.framebufferOnly = true
        view.preferredFramesPerSecond = 60
        view.isPaused = false
        view.enableSetNeedsDisplay = false
        if let layer = view.layer as? CAMetalLayer {
            layer.maximumDrawableCount = 2
        }
        func make(_ fs: String) -> MTLRenderPipelineState? {
            let d = MTLRenderPipelineDescriptor()
            d.vertexFunction = lib.makeFunction(name: "vs_main")
            d.fragmentFunction = lib.makeFunction(name: fs)
            d.colorAttachments[0].pixelFormat = view.colorPixelFormat
            return try? dev.makeRenderPipelineState(descriptor: d)
        }
        guard let p1 = make("fs_main"), let p2 = make("fs_idle") else { return nil }
        pipeline = p1
        idlePipeline = p2
        super.init()
        CVMetalTextureCacheCreate(nil, nil, dev, nil, &cache)
        view.delegate = self
    }

    func setFrame(_ pb: CVPixelBuffer, _ meta: VideoMeta) {
        lock.lock()
        frame = (pb, meta)
        frameIsNew = true
        lock.unlock()
    }

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {}

    func draw(in view: MTKView) {
        guard let drawable = view.currentDrawable, let rpd = view.currentRenderPassDescriptor,
              let cb = queue.makeCommandBuffer() else { return }
        lock.lock()
        let f = frame
        let isNew = frameIsNew
        frameIsNew = false
        lock.unlock()

        rpd.colorAttachments[0].loadAction = .clear
        rpd.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 1)
        guard let enc = cb.makeRenderCommandEncoder(descriptor: rpd) else { return }
        let w = Double(view.drawableSize.width), h = Double(view.drawableSize.height)

        var cvTex: CVMetalTexture?
        var texture: MTLTexture?
        if let f = f, let cache = cache {
            let tw = CVPixelBufferGetWidth(f.pb), th = CVPixelBufferGetHeight(f.pb)
            if CVMetalTextureCacheCreateTextureFromImage(nil, cache, f.pb, nil, .bgra8Unorm, tw, th, 0, &cvTex) == kCVReturnSuccess,
               let t = cvTex {
                texture = CVMetalTextureGetTexture(t)
            }
        }

        if let f = f, let texture = texture {
            let qNow = currentPose?() ?? f.meta.quat
            // render-head <- current-head
            let rot = simd_float3x3(simd_normalize(f.meta.quat.inverse * qNow))
            let tanH = tan(f.meta.fovH * .pi / 360), tanV = tan(f.meta.fovV * .pi / 360)
            enc.setRenderPipelineState(pipeline)
            enc.setFragmentTexture(texture, index: 0)
            for eye in 0..<2 {
                enc.setViewport(MTLViewport(originX: Double(eye) * w / 2, originY: 0, width: w / 2, height: h, znear: 0, zfar: 1))
                var u = Uniforms(rot: rot, tanDispV: lens.displayHalfFovV, k1: lens.k1, k2: lens.k2,
                                 tanRenderH: tanH, tanRenderV: tanV,
                                 offX: eye == 0 ? lens.ipdShift : -lens.ipdShift, offY: 0,
                                 eye: Float(eye), aspect: Float((w / 2) / h))
                enc.setFragmentBytes(&u, length: MemoryLayout<Uniforms>.stride, index: 0)
                enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
            }
            if isNew {
                shown += 1
                let nowUs = nowMicros()
                if f.meta.poseTs > 0, nowUs >= f.meta.poseTs { lastLatencyMs = Double(nowUs - f.meta.poseTs) / 1000 }
                lastHostMs = f.meta.hostMs
            }
        } else {
            enc.setRenderPipelineState(idlePipeline)
            for eye in 0..<2 {
                enc.setViewport(MTLViewport(originX: Double(eye) * w / 2, originY: 0, width: w / 2, height: h, znear: 0, zfar: 1))
                enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
            }
        }
        enc.endEncoding()
        cb.present(drawable)
        cb.addCompletedHandler { _ in _ = cvTex } // keep the CVMetalTexture alive until the GPU is done
        cb.commit()

        let now = CACurrentMediaTime()
        if now - statT0 >= 0.5 {
            let fps = Double(shown) / (now - statT0)
            shown = 0
            statT0 = now
            let text: String
            if f == nil { text = "PCからの映像を待っています" }
            else { text = String(format: "往復 %.0f ms   映像 %.0f fps   PC内 %.0f ms", lastLatencyMs, fps, lastHostMs) }
            onStats?(text)
        }
    }
}
