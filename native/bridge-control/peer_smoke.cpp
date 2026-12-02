// First-party native protocol fixture. No browser access, native loading,
// network, arbitrary command handling or persistent credentials.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <bcrypt.h>
#include <fcntl.h>
#include <io.h>
#include <array>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <algorithm>

using Frame = std::array<unsigned char, 64>;

class Peer {
public:
    ~Peer() {
        SecureZeroMemory(key_.data(), key_.size());
        if (algorithm_) BCryptCloseAlgorithmProvider(algorithm_, 0);
    }
    Peer() = default;
    Peer(const Peer&) = delete;
    Peer& operator=(const Peer&) = delete;

    bool initialize() {
        return read_exact(session_.data(), session_.size())
            && read_exact(key_.data(), key_.size())
            && BCryptOpenAlgorithmProvider(&algorithm_, BCRYPT_SHA256_ALGORITHM,
                    nullptr, BCRYPT_ALG_HANDLE_HMAC_FLAG) >= 0;
    }
    bool send(unsigned char control, std::uint64_t seq) {
        Frame frame{};
        std::memcpy(frame.data(), "BMSB", 4);
        frame[4] = 1;
        frame[5] = 2;
        frame[6] = control;
        std::copy(session_.begin(), session_.end(), frame.begin() + 8);
        for (int i = 0; i < 8; ++i)
            frame[24 + i] = static_cast<unsigned char>(seq >> (56 - i * 8));
        if (!tag(frame, frame.data() + 32)) return false;
        return std::fwrite(frame.data(), 1, frame.size(), stdout) == frame.size()
            && std::fflush(stdout) == 0;
    }
    bool expect(unsigned char control, std::uint64_t seq) {
        Frame frame{};
        std::array<unsigned char, 32> expected{};
        if (!read_exact(frame.data(), frame.size()) || !tag(frame, expected.data()))
            return false;
        // Compare all 32 tag bytes before decoding header fields.
        volatile unsigned char diff = 0;
        for (std::size_t i = 0; i < expected.size(); ++i)
            diff = static_cast<unsigned char>(diff | (expected[i] ^ frame[32 + i]));
        if (diff != 0) return false;
        if (std::memcmp(frame.data(), "BMSB", 4) != 0 ||
            frame[4] != 1 || frame[5] != 1 || frame[6] != control || frame[7] != 0 ||
            !std::equal(session_.begin(), session_.end(), frame.begin() + 8)) return false;
        std::uint64_t actual = 0;
        for (int i = 0; i < 8; ++i) actual = (actual << 8) | frame[24 + i];
        return actual == seq;
    }
private:
    static bool read_exact(unsigned char* out, std::size_t length) {
        return std::fread(out, 1, length, stdin) == length;
    }
    bool tag(Frame& frame, unsigned char* out) {
        return BCryptHash(algorithm_, key_.data(), static_cast<ULONG>(key_.size()),
                   frame.data(), 32, out, 32) >= 0;
    }
    BCRYPT_ALG_HANDLE algorithm_ = nullptr;
    std::array<unsigned char, 16> session_{};
    std::array<unsigned char, 32> key_{};
};

int main() {
    if (_setmode(_fileno(stdin), _O_BINARY) == -1 ||
        _setmode(_fileno(stdout), _O_BINARY) == -1) return 10;
    Peer peer;
    if (!peer.initialize()) return 10;
    if (!peer.send(3, 1)) return 11; // Ready
    if (!peer.expect(1, 1)) return 12; // Ping
    if (!peer.send(4, 2)) return 11; // Pong
    if (!peer.expect(2, 2)) return 12; // Stop
    if (!peer.send(5, 3)) return 11; // Stopped
    return 0;
}
