import Foundation
import Darwin

/// Thin POSIX UDP socket: one local port, one destination, a blocking receive thread.
final class UDPSocket {
    private var fd: Int32 = -1
    private var dest = sockaddr_in()
    private var running = false
    var onPacket: (([UInt8]) -> Void)?

    @discardableResult
    func open(host: String, port: UInt16) -> Bool {
        close()
        fd = socket(AF_INET, SOCK_DGRAM, 0)
        guard fd >= 0 else { return false }
        var yes: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))
        var buf: Int32 = 4 * 1024 * 1024
        setsockopt(fd, SOL_SOCKET, SO_RCVBUF, &buf, socklen_t(MemoryLayout<Int32>.size))
        setsockopt(fd, SOL_SOCKET, SO_SNDBUF, &buf, socklen_t(MemoryLayout<Int32>.size))
        var tos: Int32 = 0xB8 // DSCP EF -> Wi-Fi "voice" queue when the AP honours it
        setsockopt(fd, IPPROTO_IP, IP_TOS, &tos, socklen_t(MemoryLayout<Int32>.size))

        var local = sockaddr_in()
        local.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        local.sin_family = sa_family_t(AF_INET)
        local.sin_port = 0
        local.sin_addr = in_addr(s_addr: 0)
        let bindRes = withUnsafePointer(to: &local) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard bindRes == 0 else { close(); return false }

        dest = sockaddr_in()
        dest.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        dest.sin_family = sa_family_t(AF_INET)
        dest.sin_port = port.bigEndian
        guard inet_pton(AF_INET, host, &dest.sin_addr) == 1 else { close(); return false }

        running = true
        let sock = fd
        let t = Thread { [weak self] in
            var rx = [UInt8](repeating: 0, count: 2048)
            while let s = self, s.running {
                let n = recv(sock, &rx, rx.count, 0)
                if n > 0 { s.onPacket?(Array(rx[0..<n])) }
                else if n < 0 && !s.running { break }
            }
        }
        t.name = "udp-rx"
        t.qualityOfService = .userInteractive
        t.start()
        return true
    }

    func send(_ bytes: [UInt8]) {
        guard fd >= 0 else { return }
        var d = dest
        bytes.withUnsafeBufferPointer { p in
            withUnsafePointer(to: &d) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                    _ = sendto(fd, p.baseAddress, p.count, 0, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
                }
            }
        }
    }

    func close() {
        running = false
        if fd >= 0 {
            shutdown(fd, SHUT_RDWR)
            Darwin.close(fd)
            fd = -1
        }
    }
}
