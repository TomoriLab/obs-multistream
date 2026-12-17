// Keep version-sensitive OBS struct layouts in the SDK's own language.
// Session policy, packet limits, timing and network handling are in Rust.
#include <obs-module.h>
#include <obs-avc.h>
#include <atomic>
#include <new>

extern "C" {
void oms_sink_release(const void *) noexcept;
void oms_sink_cancel(const void *) noexcept;
void oms_sink_push(const void *, encoder_packet *, bool, size_t, const uint8_t *, size_t) noexcept;
uint64_t oms_sink_bytes(const void *) noexcept;
int oms_sink_drops(const void *) noexcept;
}

namespace {
struct Capture {
    obs_output_t *output;
    const void *sink = nullptr;
    std::atomic_bool ended{false};
    bool sent_video = false;
    bool sent_audio = false;
};

void *create(obs_data_t *, obs_output_t *output)
{
    return new (std::nothrow) Capture{output};
}

void destroy(void *opaque)
{
    auto *ctx = static_cast<Capture *>(opaque);
    if (ctx && ctx->sink)
        oms_sink_release(ctx->sink);
    delete ctx;
}

bool start(void *opaque)
{
    auto *ctx = static_cast<Capture *>(opaque);
    // The controller starts capture only after the server accepts publication.
    return ctx->sink && obs_output_can_begin_data_capture(ctx->output, 0) &&
           obs_output_initialize_encoders(ctx->output, 0);
}

void stop(void *opaque, uint64_t)
{
    auto *ctx = static_cast<Capture *>(opaque);
    if (ctx->sink)
        oms_sink_cancel(ctx->sink);
    if (!ctx->ended.exchange(true)) {
        obs_output_signal_stop(ctx->output, OBS_OUTPUT_SUCCESS);
    } else if (!obs_output_active(ctx->output)) {
        // libobs resets its completion event on every force-stop. An inactive output has no
        // capture thread left to signal it. Keep the first error code in the Rust observer.
        obs_output_end_data_capture(ctx->output);
    }
}

void encoded(void *opaque, encoder_packet *packet)
{
    auto *ctx = static_cast<Capture *>(opaque);
    if (!ctx->sink || ctx->ended.load())
        return;
    if (!packet || !packet->data || !packet->size) {
        oms_sink_push(ctx->sink, nullptr, false, 0, nullptr, 0);
        return;
    }
    const bool video = packet->type == OBS_ENCODER_VIDEO;
    auto &sent = video ? ctx->sent_video : ctx->sent_audio;
    uint8_t *data = nullptr;
    size_t size = 0;
    if (!sent) {
        auto *encoder = video ? obs_output_get_video_encoder(ctx->output)
                              : obs_output_get_audio_encoder(ctx->output, 0);
        if (!obs_encoder_get_extra_data(encoder, &data, &size) || !size) {
            oms_sink_push(ctx->sink, nullptr, false, 0, nullptr, 0);
            return;
        }
        sent = true;
    }
    oms_sink_push(ctx->sink, packet, video, packet->size, data, size);
}

uint64_t total(void *opaque)
{
    auto *ctx = static_cast<Capture *>(opaque);
    return ctx->sink ? oms_sink_bytes(ctx->sink) : 0;
}

int drops(void *opaque)
{
    auto *ctx = static_cast<Capture *>(opaque);
    return ctx->sink ? oms_sink_drops(ctx->sink) : 0;
}
}

extern "C" void oms_register_capture() noexcept
{
    obs_output_info info{};
    info.id = "obs_multistream_capture";
    info.flags = OBS_OUTPUT_AV | OBS_OUTPUT_ENCODED;
    info.get_name = [](void *) { return "OBS Multistream H.264/AAC"; };
    info.create = create;
    info.destroy = destroy;
    info.start = start;
    info.stop = stop;
    info.encoded_packet = encoded;
    info.get_total_bytes = total;
    info.get_dropped_frames = drops;
    info.encoded_video_codecs = "h264";
    info.encoded_audio_codecs = "aac";
    obs_register_output(&info);
}

extern "C" bool oms_attach(obs_output_t *output, const void *sink) noexcept
{
    auto *ctx = static_cast<Capture *>(obs_obj_get_data(output));
    if (!ctx || ctx->sink)
        return false;
    ctx->sink = sink;
    return true;
}

extern "C" void oms_signal_failure(obs_output_t *output, int code) noexcept
{
    auto *ctx = static_cast<Capture *>(obs_obj_get_data(output));
    if (ctx && !ctx->ended.exchange(true))
        obs_output_signal_stop(output, code);
}

extern "C" encoder_packet *oms_retain_packet(encoder_packet *src) noexcept
{
    auto *packet = new (std::nothrow) encoder_packet{};
    if (packet)
        obs_encoder_packet_ref(packet, src);
    return packet;
}

extern "C" void oms_release_packet(encoder_packet *packet) noexcept
{
    obs_encoder_packet_release(packet);
    delete packet;
}

// AVC conversion is intentionally performed on the sender thread.
extern "C" bool oms_packet_data(encoder_packet *packet, const uint8_t **data, size_t *size,
                                int64_t *dts_usec, int64_t *pts, int64_t *dts,
                                int32_t *denominator, bool *keyframe, bool convert_avc) noexcept
{
    if (convert_avc && packet->type == OBS_ENCODER_VIDEO) {
        encoder_packet avc{};
        obs_parse_avc_packet(&avc, packet);
        obs_encoder_packet_release(packet);
        *packet = avc;
    }
    *data = packet->data;
    *size = packet->size;
    *dts_usec = packet->dts_usec;
    *pts = packet->pts;
    *dts = packet->dts;
    *denominator = packet->timebase_den;
    *keyframe = packet->keyframe;
    return packet->data && packet->size;
}

// Read the current program output on the UI thread without retaining any SDK-owned strings.
extern "C" bool oms_program_format(uint32_t *width, uint32_t *height, uint32_t *fps_num,
                                   uint32_t *fps_den, uint32_t *rate, uint32_t *channels,
                                   bool *hdr) noexcept
{
    obs_video_info video{};
    obs_audio_info audio{};
    if (!obs_get_video_info(&video) || !obs_get_audio_info(&audio) ||
        !video.output_width || !video.output_height || !video.fps_num || !video.fps_den)
        return false;
    *width = video.output_width;
    *height = video.output_height;
    *fps_num = video.fps_num;
    *fps_den = video.fps_den;
    *rate = audio.samples_per_sec;
    *channels = get_audio_channels(audio.speakers);
    *hdr = video.colorspace == VIDEO_CS_2100_PQ || video.colorspace == VIDEO_CS_2100_HLG;
    return true;
}
