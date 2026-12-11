import SwiftUI

struct ContentView: View {
    @AppStorage("host") private var host = ""
    @AppStorage("port") private var port = 9000
    @AppStorage("orientationA") private var orientationA = true
    @AppStorage("invert") private var invert = false
    @AppStorage("sendCamera") private var sendCamera = true
    @AppStorage("camFov") private var camFov = 65.0
    @AppStorage("k1") private var k1 = 0.22
    @AppStorage("k2") private var k2 = 0.24
    @AppStorage("fovScale") private var fovScale = 1.0
    @AppStorage("ipdShift") private var ipdShift = 0.0
    @AppStorage("hud") private var hud = true
    @State private var running = false

    var body: some View {
        NavigationView {
            Form {
                Section(header: Text("接続")) {
                    TextField("PCのIPアドレス (例 192.168.0.10)", text: $host)
                        .keyboardType(.numbersAndPunctuation)
                        .autocapitalization(.none)
                        .disableAutocorrection(true)
                    Stepper("ポート: \(port)", value: $port, in: 1024...65535)
                }
                Section(header: Text("向き")) {
                    Picker("スマホの置き方", selection: $orientationA) {
                        Text("横向き (上が左)").tag(true)
                        Text("横向き (上が右)").tag(false)
                    }
                    .pickerStyle(SegmentedPickerStyle())
                    Toggle("回転が逆のときはオンにしてください", isOn: $invert)
                }
                Section(header: Text("パススルー")) {
                    Toggle("カメラ映像をPCへ送信する", isOn: $sendCamera)
                    HStack { Text("カメラの視野角"); Slider(value: $camFov, in: 50...90); Text("\(Int(camFov))°") }
                }
                Section(header: Text("レンズ補正")) {
                    HStack { Text("歪み k1"); Slider(value: $k1, in: 0...0.6); Text(String(format: "%.2f", k1)) }
                    HStack { Text("歪み k2"); Slider(value: $k2, in: 0...0.6); Text(String(format: "%.2f", k2)) }
                    HStack { Text("視野の広さ"); Slider(value: $fovScale, in: 0.6...1.5); Text(String(format: "%.2f", fovScale)) }
                    HStack { Text("中心位置"); Slider(value: $ipdShift, in: -0.2...0.2); Text(String(format: "%.2f", ipdShift)) }
                }
                Section(header: Text("表示")) {
                    Toggle("遅延などの情報を表示する", isOn: $hud)
                }
                Section {
                    Button(action: { running = true }) {
                        Text("VRを開始").frame(maxWidth: .infinity).font(.headline)
                    }
                    .disabled(host.trimmingCharacters(in: .whitespaces).isEmpty)
                    Text("ゴーグルに入れたあと、画面を3回タップすると終了します。長押しで情報表示を切り替えられます。")
                        .font(.footnote).foregroundColor(.secondary)
                }
            }
            .navigationTitle("VROS")
        }
        .navigationViewStyle(StackNavigationViewStyle())
        .fullScreenCover(isPresented: $running) {
            VRView(config: config, onClose: { running = false })
                .ignoresSafeArea()
                .statusBar(hidden: true)
        }
    }

    private var config: VRConfig {
        VRConfig(host: host.trimmingCharacters(in: .whitespaces), port: UInt16(port),
                 orientationA: orientationA, invertRotation: invert, sendCamera: sendCamera,
                 cameraFovDeg: Float(camFov),
                 lens: LensSettings(k1: Float(k1), k2: Float(k2), displayHalfFovV: Float(fovScale), ipdShift: Float(ipdShift)),
                 showHUD: hud)
    }
}
