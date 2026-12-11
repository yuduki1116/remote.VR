import CoreMotion
import Foundation
import simd

/// Head orientation in OpenVR coordinates (right-handed, +Y up, -Z forward), derived from CoreMotion.
final class MotionTracker {
    private let mm = CMMotionManager()
    private let queue = OperationQueue()
    var orientationA = true // true: top of the phone points to the user's left (landscape, home indicator on the right)
    var invert = false      // flip if the head turns the wrong way
    var onPose: ((simd_quatf, UInt64) -> Void)?

    // reference frame (x?, y?, z up) -> OpenVR (x, y up, z back)
    private static let refToVR = simd_quatf(simd_float3x3(columns: (
        simd_float3(1, 0, 0), simd_float3(0, 0, -1), simd_float3(0, 1, 0))))
    // head axes expressed in device axes (columns: head X right, head Y up, head Z back)
    private static let devFromHeadA = simd_quatf(simd_float3x3(columns: (
        simd_float3(0, -1, 0), simd_float3(1, 0, 0), simd_float3(0, 0, 1))))
    private static let devFromHeadB = simd_quatf(simd_float3x3(columns: (
        simd_float3(0, 1, 0), simd_float3(-1, 0, 0), simd_float3(0, 0, 1))))

    func head(from a: CMQuaternion) -> simd_quatf {
        var q = simd_quatf(ix: Float(a.x), iy: Float(a.y), iz: Float(a.z), r: Float(a.w))
        if invert { q = q.inverse }
        let d = orientationA ? MotionTracker.devFromHeadA : MotionTracker.devFromHeadB
        return simd_normalize(MotionTracker.refToVR * q * d)
    }

    /// Latest orientation (for drawing / timewarp); safe to call from any thread.
    func current() -> simd_quatf {
        guard let m = mm.deviceMotion else { return simd_quatf(ix: 0, iy: 0, iz: 0, r: 1) }
        return head(from: m.attitude.quaternion)
    }

    func start() {
        guard mm.isDeviceMotionAvailable else { return }
        queue.maxConcurrentOperationCount = 1
        queue.qualityOfService = .userInteractive
        mm.deviceMotionUpdateInterval = 1.0 / 100.0
        mm.startDeviceMotionUpdates(using: .xArbitraryZVertical, to: queue) { [weak self] motion, _ in
            guard let self = self, let m = motion else { return }
            self.onPose?(self.head(from: m.attitude.quaternion), nowMicros())
        }
    }

    func stop() { mm.stopDeviceMotionUpdates() }
}
