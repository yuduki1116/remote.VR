import AVFoundation
import CoreImage
import ImageIO
import simd

/// Captures the back camera and streams JPEG frames (with the head pose at capture time) to the PC.
final class CameraSender: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
    private let session = AVCaptureSession()
    private let output = AVCaptureVideoDataOutput()
    private let queue = DispatchQueue(label: "vros.camera", qos: .userInitiated)
    private let ciContext = CIContext(options: [.cacheIntermediates: false])
    private var frameId: UInt32 = 0
    private var lastSent: CFTimeInterval = 0

    var socket: UDPSocket?
    var poseProvider: (() -> simd_quatf)?
    var orientationA = true
    var fovDeg: Float = 65
    var targetFPS: Double = 30
    var jpegQuality: CGFloat = 0.5

    func start() {
        AVCaptureDevice.requestAccess(for: .video) { [weak self] ok in
            guard ok, let self = self else { return }
            self.queue.async { self.configureAndRun() }
        }
    }

    private func configureAndRun() {
        session.beginConfiguration()
        session.sessionPreset = .hd1280x720
        guard let dev = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: .back),
              let input = try? AVCaptureDeviceInput(device: dev), session.canAddInput(input) else {
            session.commitConfiguration()
            return
        }
        session.addInput(input)
        output.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA]
        output.alwaysDiscardsLateVideoFrames = true
        output.setSampleBufferDelegate(self, queue: queue)
        if session.canAddOutput(output) { session.addOutput(output) }
        if let c = output.connection(with: .video), c.isVideoOrientationSupported {
            // AVCaptureVideoOrientation.landscapeRight == UIDeviceOrientation.landscapeLeft (top of phone to the left)
            c.videoOrientation = orientationA ? .landscapeRight : .landscapeLeft
        }
        session.commitConfiguration()
        session.startRunning()
    }

    func stop() {
        queue.async { [weak self] in
            self?.output.setSampleBufferDelegate(nil, queue: nil)
            self?.session.stopRunning()
        }
    }

    func captureOutput(_ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
        let now = CACurrentMediaTime()
        if now - lastSent < (1.0 / targetFPS) - 0.004 { return }
        lastSent = now
        guard let sock = socket, let pb = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
        let q = poseProvider?() ?? simd_quatf(ix: 0, iy: 0, iz: 0, r: 1)
        let ts = nowMicros()
        let image = CIImage(cvPixelBuffer: pb)
        let key = CIImageRepresentationOption(rawValue: kCGImageDestinationLossyCompressionQuality as String)
        guard let data = ciContext.jpegRepresentation(of: image, colorSpace: CGColorSpaceCreateDeviceRGB(),
                                                      options: [key: jpegQuality]) else { return }
        let w = UInt16(CVPixelBufferGetWidth(pb)), h = UInt16(CVPixelBufferGetHeight(pb))
        let packets = makeCameraPackets(frameId: frameId, ts: ts, q: q, width: w, height: h, fovDeg: fovDeg, jpeg: [UInt8](data))
        frameId &+= 1
        for p in packets { sock.send(p) }
    }
}
