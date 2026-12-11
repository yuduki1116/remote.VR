import AVFoundation
import MetalKit
import SwiftUI
import UIKit
import simd

struct VRConfig {
    var host: String
    var port: UInt16
    var orientationA: Bool
    var invertRotation: Bool
    var sendCamera: Bool
    var cameraFovDeg: Float
    var lens: LensSettings
    var showHUD: Bool
}

/// Owns the network, sensors and decoder for one VR session.
final class VRSession {
    private let socket = UDPSocket()
    private let motion = MotionTracker()
    private let camera = CameraSender()
    private let receiver = VideoReceiver()
    private let decoder = H264Decoder()
    private let decodeQueue = DispatchQueue(label: "vros.decode", qos: .userInteractive)
    private var seq: UInt32 = 0
    private(set) var renderer: VRRenderer?

    func attach(view: MTKView, config: VRConfig, onStats: @escaping (String) -> Void) -> Bool {
        guard let r = VRRenderer(view: view) else { return false }
        r.lens = config.lens
        let m = motion
        r.currentPose = { m.current() }
        r.onStats = onStats
        renderer = r

        guard socket.open(host: config.host, port: config.port) else { return false }
        motion.orientationA = config.orientationA
        motion.invert = config.invertRotation
        motion.onPose = { [weak self] q, ts in
            guard let self = self else { return }
            self.seq &+= 1
            self.socket.send(makePosePacket(seq: self.seq, ts: ts, q: q))
        }
        socket.onPacket = { [weak self] pkt in self?.receiver.handle(pkt) }
        receiver.onFrame = { [weak self] f in
            guard let self = self else { return }
            self.decodeQueue.async { self.decoder.decode(f) }
        }
        decoder.onDecoded = { [weak r] pb, meta in r?.setFrame(pb, meta) }
        motion.start()

        if config.sendCamera {
            camera.socket = socket
            camera.orientationA = config.orientationA
            camera.fovDeg = config.cameraFovDeg
            camera.poseProvider = { m.current() }
            camera.start()
        }
        return true
    }

    func stop() {
        camera.stop()
        motion.stop()
        socket.onPacket = nil
        socket.close()
    }
}

/// Full-screen Metal view for the goggles. Triple tap closes, long press toggles the HUD.
struct VRView: UIViewControllerRepresentable {
    let config: VRConfig
    let onClose: () -> Void

    func makeUIViewController(context: Context) -> VRViewController {
        VRViewController(config: config, onClose: onClose)
    }
    func updateUIViewController(_ vc: VRViewController, context: Context) {}
}

final class VRViewController: UIViewController {
    private let config: VRConfig
    private let onClose: () -> Void
    private let session = VRSession()
    private let mtk = MTKView()
    private let leftLabel = UILabel()
    private let rightLabel = UILabel()

    init(config: VRConfig, onClose: @escaping () -> Void) {
        self.config = config
        self.onClose = onClose
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError() }

    override var prefersStatusBarHidden: Bool { true }
    override var prefersHomeIndicatorAutoHidden: Bool { true }
    override var supportedInterfaceOrientations: UIInterfaceOrientationMask { .landscape }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        mtk.frame = view.bounds
        mtk.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(mtk)
        for l in [leftLabel, rightLabel] {
            l.textColor = UIColor(white: 1, alpha: 0.85)
            l.font = .monospacedSystemFont(ofSize: 13, weight: .medium)
            l.textAlignment = .center
            l.isHidden = !config.showHUD
            view.addSubview(l)
        }
        let triple = UITapGestureRecognizer(target: self, action: #selector(close))
        triple.numberOfTapsRequired = 3
        view.addGestureRecognizer(triple)
        let hold = UILongPressGestureRecognizer(target: self, action: #selector(toggleHUD))
        hold.minimumPressDuration = 1.0
        view.addGestureRecognizer(hold)

        UIApplication.shared.isIdleTimerDisabled = true
        UIScreen.main.brightness = 1.0

        let ok = session.attach(view: mtk, config: config) { [weak self] text in
            DispatchQueue.main.async {
                self?.leftLabel.text = text
                self?.rightLabel.text = text
            }
        }
        if !ok { leftLabel.isHidden = false; leftLabel.text = "接続を開始できませんでした。IPアドレスを確認してください。" }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let w = view.bounds.width / 2, h = view.bounds.height
        leftLabel.frame = CGRect(x: 0, y: h - 40, width: w, height: 24)
        rightLabel.frame = CGRect(x: w, y: h - 40, width: w, height: 24)
    }

    @objc private func toggleHUD() {
        leftLabel.isHidden.toggle()
        rightLabel.isHidden = leftLabel.isHidden
    }

    @objc private func close() {
        session.stop()
        UIApplication.shared.isIdleTimerDisabled = false
        onClose()
    }

    deinit { session.stop() }
}
