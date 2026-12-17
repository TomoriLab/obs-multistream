// Exercise real libobs reference counting, including packets dropped before AVC conversion.
#include <obs-module.h>
#include <obs-avc.h>
#include <array>
#include <cassert>
#include <cstring>
#include <thread>
#include <vector>

extern "C" {
encoder_packet *oms_retain_packet(encoder_packet *) noexcept;
void oms_release_packet(encoder_packet *) noexcept;
bool oms_packet_data(encoder_packet *, const uint8_t **, size_t *, int64_t *, int64_t *, int64_t *,
                     int32_t *, bool *, bool) noexcept;

// These callbacks belong to the Rust publisher, which is not started by this ownership test.
void oms_sink_release(const void *) noexcept { std::abort(); }
void oms_sink_cancel(const void *) noexcept { std::abort(); }
void oms_sink_push(const void *, encoder_packet *, bool, size_t, const uint8_t *, size_t) noexcept { std::abort(); }
uint64_t oms_sink_bytes(const void *) noexcept { std::abort(); }
int oms_sink_drops(const void *) noexcept { std::abort(); }
}

namespace {
constexpr std::array<uint8_t, 8> annex_b{0, 0, 0, 1, 0x65, 0x88, 0x84, 0x21};
constexpr std::array<uint8_t, 8> length_prefixed{0, 0, 0, 4, 0x65, 0x88, 0x84, 0x21};

encoder_packet source(bool video)
{
    auto bytes = annex_b;
    encoder_packet borrowed{};
    borrowed.data = bytes.data();
    borrowed.size = bytes.size();
    borrowed.pts = 32;
    borrowed.dts = 30;
    borrowed.dts_usec = 500000;
    borrowed.timebase_num = 1;
    borrowed.timebase_den = 60;

    // Obtain the SDK's reference-counted allocation without assuming its private prefix layout.
    encoder_packet owned{};
    obs_parse_avc_packet(&owned, &borrowed);
    assert(owned.size == annex_b.size());
    std::memcpy(owned.data, annex_b.data(), annex_b.size());
    owned.type = video ? OBS_ENCODER_VIDEO : OBS_ENCODER_AUDIO;
    owned.keyframe = video;
    return owned;
}

void consume(encoder_packet *packet, bool video, bool convert)
{
    const uint8_t *data = nullptr;
    size_t size = 0;
    int64_t micros = 0, pts = 0, dts = 0;
    int32_t denominator = 0;
    bool key = false;
    assert(oms_packet_data(packet, &data, &size, &micros, &pts, &dts, &denominator, &key, convert));
    assert(micros == 500000 && pts == 32 && dts == 30 && denominator == 60 && key == video);
    const auto &expected = video && convert ? length_prefixed : annex_b;
    assert(size == expected.size());
    assert(std::memcmp(data, expected.data(), size) == 0);
    oms_release_packet(packet);
}
}

int main()
{
    const auto baseline = bnum_allocs();
    for (bool video : {false, true}) {
        std::vector<encoder_packet *> first, second, cancelled;
        for (unsigned i = 0; i < 1024; ++i) {
            auto packet = source(video);
            for (auto *channel : {&first, &second, &cancelled}) {
                auto *copy = oms_retain_packet(&packet);
                assert(copy && copy->data == packet.data);
                channel->push_back(copy);
            }
            obs_encoder_packet_release(&packet);
        }
        std::jthread primary([&] { for (auto *item : first) consume(item, video, true); });
        std::jthread standby([&] { for (auto *item : second) consume(item, video, false); });
        for (auto *item : cancelled)
            oms_release_packet(item);
    }
    assert(bnum_allocs() == baseline);
}
