// VROS SteamVR driver: a "virtual HMD" whose head pose comes from the VROS host (UDP 127.0.0.1:9100)
// and whose compositor window is captured by the host and streamed to the iPhone.
#include "openvr_driver.h"

#include <atomic>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <mutex>
#include <string>
#include <thread>

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <ws2tcpip.h>
typedef SOCKET sock_t;
#define VROS_EXPORT extern "C" __declspec(dllexport)
static void sock_close(sock_t s) { closesocket(s); }
#else
#include <arpa/inet.h>
#include <netinet/in.h>
#include <sys/socket.h>
#include <unistd.h>
typedef int sock_t;
#define INVALID_SOCKET (-1)
#define VROS_EXPORT extern "C" __attribute__((visibility("default")))
static void sock_close(sock_t s) { shutdown(s, SHUT_RDWR); close(s); }
#endif

using namespace vr;

static const char *kSection = "driver_vros";

namespace {

struct PoseBox {
    std::mutex m;
    double q[4] = {1, 0, 0, 0}; // w x y z
    std::chrono::steady_clock::time_point last{};
} g_pose;

class UdpPoseReceiver {
public:
    bool Start(int port) {
#ifdef _WIN32
        WSADATA wsa;
        WSAStartup(MAKEWORD(2, 2), &wsa);
#endif
        sock_ = socket(AF_INET, SOCK_DGRAM, 0);
        if (sock_ == INVALID_SOCKET) return false;
        int yes = 1;
        setsockopt(sock_, SOL_SOCKET, SO_REUSEADDR, (const char *)&yes, sizeof(yes));
        sockaddr_in a{};
        a.sin_family = AF_INET;
        a.sin_port = htons((uint16_t)port);
        inet_pton(AF_INET, "127.0.0.1", &a.sin_addr);
        if (bind(sock_, (sockaddr *)&a, sizeof(a)) != 0) return false;
        running_ = true;
        th_ = std::thread([this] { Loop(); });
        return true;
    }
    void Stop() {
        running_ = false;
        if (sock_ != INVALID_SOCKET) sock_close(sock_);
        if (th_.joinable()) th_.join();
        sock_ = INVALID_SOCKET;
    }

private:
    void Loop() {
        char buf[64];
        while (running_) {
            int n = (int)recv(sock_, buf, sizeof(buf), 0);
            if (n < 20) {
                if (n < 0 && !running_) break;
                if (n <= 0) std::this_thread::sleep_for(std::chrono::milliseconds(2));
                continue;
            }
            if (memcmp(buf, "VRDP", 4) != 0) continue;
            float f[4];
            memcpy(f, buf + 4, 16); // x y z w (little endian)
            double len = std::sqrt((double)f[0] * f[0] + (double)f[1] * f[1] + (double)f[2] * f[2] + (double)f[3] * f[3]);
            if (len < 1e-6) continue;
            std::lock_guard<std::mutex> lk(g_pose.m);
            g_pose.q[0] = f[3] / len;
            g_pose.q[1] = f[0] / len;
            g_pose.q[2] = f[1] / len;
            g_pose.q[3] = f[2] / len;
            g_pose.last = std::chrono::steady_clock::now();
        }
    }
    sock_t sock_ = INVALID_SOCKET;
    std::atomic<bool> running_{false};
    std::thread th_;
};

class VrosHmd : public ITrackedDeviceServerDriver, public IVRDisplayComponent {
public:
    virtual ~VrosHmd() = default;
    VrosHmd() {
        auto *s = VRSettings();
        win_x_ = s->GetInt32(kSection, "windowX");
        win_y_ = s->GetInt32(kSection, "windowY");
        win_w_ = (uint32_t)s->GetInt32(kSection, "windowWidth");
        win_h_ = (uint32_t)s->GetInt32(kSection, "windowHeight");
        render_w_ = (uint32_t)s->GetInt32(kSection, "renderWidth");
        render_h_ = (uint32_t)s->GetInt32(kSection, "renderHeight");
        fov_h_deg_ = s->GetFloat(kSection, "fovHorizontalDegrees");
        ipd_ = s->GetFloat(kSection, "ipd");
        height_ = s->GetFloat(kSection, "hmdHeight");
        port_ = s->GetInt32(kSection, "udpPort");
        if (win_w_ == 0) win_w_ = 1920;
        if (win_h_ == 0) win_h_ = 1080;
        if (render_w_ == 0) render_w_ = win_w_ / 2;
        if (render_h_ == 0) render_h_ = win_h_;
        if (fov_h_deg_ < 40.f) fov_h_deg_ = 100.f;
        if (ipd_ <= 0.f) ipd_ = 0.063f;
        if (port_ == 0) port_ = 9100;
    }

    EVRInitError Activate(uint32_t unObjectId) override {
        id_ = unObjectId;
        auto *p = VRProperties();
        PropertyContainerHandle_t c = p->TrackedDeviceToPropertyContainer(id_);
        p->SetStringProperty(c, Prop_ModelNumber_String, "VROS iPhone HMD");
        p->SetStringProperty(c, Prop_ManufacturerName_String, "VROS");
        p->SetStringProperty(c, Prop_TrackingSystemName_String, "vros");
        p->SetStringProperty(c, Prop_RenderModelName_String, "generic_hmd");
        p->SetFloatProperty(c, Prop_UserIpdMeters_Float, ipd_);
        p->SetFloatProperty(c, Prop_UserHeadToEyeDepthMeters_Float, 0.f);
        p->SetFloatProperty(c, Prop_DisplayFrequency_Float, 60.f);
        p->SetFloatProperty(c, Prop_SecondsFromVsyncToPhotons_Float, 0.011f);
        p->SetBoolProperty(c, Prop_IsOnDesktop_Bool, true);
        p->SetBoolProperty(c, Prop_DisplayDebugMode_Bool, false);
        p->SetBoolProperty(c, Prop_ContainsProximitySensor_Bool, false);
        p->SetBoolProperty(c, Prop_HasCamera_Bool, false);

        rx_.Start(port_);
        running_ = true;
        pose_thread_ = std::thread([this] {
            while (running_) {
                VRServerDriverHost()->TrackedDevicePoseUpdated(id_, GetPose(), sizeof(DriverPose_t));
                std::this_thread::sleep_for(std::chrono::milliseconds(4));
            }
        });
        return VRInitError_None;
    }

    void Deactivate() override {
        running_ = false;
        if (pose_thread_.joinable()) pose_thread_.join();
        rx_.Stop();
        id_ = k_unTrackedDeviceIndexInvalid;
    }

    void EnterStandby() override {}
    void *GetComponent(const char *name) override {
        if (strcmp(name, IVRDisplayComponent_Version) == 0) return static_cast<IVRDisplayComponent *>(this);
        return nullptr;
    }
    void DebugRequest(const char *, char *buf, uint32_t size) override {
        if (size > 0) buf[0] = 0;
    }

    DriverPose_t GetPose() override {
        DriverPose_t pose = {0};
        pose.poseIsValid = true;
        pose.deviceIsConnected = true;
        pose.result = TrackingResult_Running_OK;
        pose.shouldApplyHeadModel = false;
        pose.willDriftInYaw = false;
        pose.qWorldFromDriverRotation.w = 1.0;
        pose.qDriverFromHeadRotation.w = 1.0;
        pose.vecPosition[1] = height_;
        std::lock_guard<std::mutex> lk(g_pose.m);
        pose.qRotation.w = g_pose.q[0];
        pose.qRotation.x = g_pose.q[1];
        pose.qRotation.y = g_pose.q[2];
        pose.qRotation.z = g_pose.q[3];
        return pose;
    }

    // ---- IVRDisplayComponent ----
    void GetWindowBounds(int32_t *x, int32_t *y, uint32_t *w, uint32_t *h) override {
        *x = win_x_;
        *y = win_y_;
        *w = win_w_;
        *h = win_h_;
    }
    bool IsDisplayOnDesktop() override { return true; }
    bool IsDisplayRealDisplay() override { return false; }
    void GetRecommendedRenderTargetSize(uint32_t *w, uint32_t *h) override {
        *w = render_w_;
        *h = render_h_;
    }
    void GetEyeOutputViewport(EVREye eye, uint32_t *x, uint32_t *y, uint32_t *w, uint32_t *h) override {
        *y = 0;
        *w = win_w_ / 2;
        *h = win_h_;
        *x = (eye == Eye_Left) ? 0 : win_w_ / 2;
    }
    void GetProjectionRaw(EVREye, float *l, float *r, float *t, float *b) override {
        const float pi = 3.14159265358979f;
        float tan_h = std::tan(fov_h_deg_ * pi / 360.0f);
        float tan_v = tan_h * (float)win_h_ / ((float)win_w_ * 0.5f);
        *l = -tan_h;
        *r = tan_h;
        *t = -tan_v;
        *b = tan_v;
    }
    DistortionCoordinates_t ComputeDistortion(EVREye, float u, float v) override {
        DistortionCoordinates_t d;
        d.rfRed[0] = d.rfGreen[0] = d.rfBlue[0] = u;
        d.rfRed[1] = d.rfGreen[1] = d.rfBlue[1] = v;
        return d;
    }
    bool ComputeInverseDistortion(HmdVector2_t *, EVREye, uint32_t, float, float) override { return false; }

private:
    uint32_t id_ = k_unTrackedDeviceIndexInvalid;
    int32_t win_x_ = 0, win_y_ = 0;
    uint32_t win_w_ = 1920, win_h_ = 1080, render_w_ = 960, render_h_ = 1080;
    float fov_h_deg_ = 100.f, ipd_ = 0.063f, height_ = 1.6f;
    int port_ = 9100;
    UdpPoseReceiver rx_;
    std::atomic<bool> running_{false};
    std::thread pose_thread_;
};

class VrosProvider : public IServerTrackedDeviceProvider {
public:
    EVRInitError Init(IVRDriverContext *ctx) override {
        VR_INIT_SERVER_DRIVER_CONTEXT(ctx);
        hmd_ = new VrosHmd();
        VRServerDriverHost()->TrackedDeviceAdded("VROS-HMD-0001", TrackedDeviceClass_HMD, hmd_);
        return VRInitError_None;
    }
    void Cleanup() override {
        delete hmd_;
        hmd_ = nullptr;
    }
    const char *const *GetInterfaceVersions() override { return k_InterfaceVersions; }
    void RunFrame() override {}
    bool ShouldBlockStandbyMode() override { return false; }
    void EnterStandby() override {}
    void LeaveStandby() override {}

private:
    VrosHmd *hmd_ = nullptr;
};

VrosProvider g_provider;

} // namespace

VROS_EXPORT void *HmdDriverFactory(const char *name, int *ret) {
    if (strcmp(name, IServerTrackedDeviceProvider_Version) == 0) return &g_provider;
    if (ret) *ret = VRInitError_Init_InterfaceNotFound;
    return nullptr;
}
