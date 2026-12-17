#include <obs-module.h>
#include <obs-nix-platform.h>
#include <wayland-client.h>
#include <wayland-server.h>
#include <sys/socket.h>
#include <cstdio>
#include <cassert>
#include <thread>

extern "C" {
void oms_register_capture() noexcept;
bool oms_attach(obs_output_t *, const void *) noexcept;
void oms_signal_failure(obs_output_t *, int) noexcept;
static int releases, cancellations;
void oms_sink_release(const void *) noexcept { ++releases; }
void oms_sink_cancel(const void *) noexcept { ++cancellations; }
void oms_sink_push(const void *, encoder_packet *, bool, size_t, const uint8_t *, size_t) noexcept
{
    std::abort();
}
uint64_t oms_sink_bytes(const void *) noexcept { return 0; }
int oms_sink_drops(const void *) noexcept { return 0; }
}

int main(int argc, char *argv[])
{
    // Run libobs without access to a desktop or a graphics device.
    auto *server = wl_display_create();
    int pair[2];
    assert(server && socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, pair) == 0);
    assert(wl_client_create(server, pair[0]));
    auto *display = wl_display_connect_to_fd(pair[1]);
    assert(display);
    std::thread worker([&] { wl_display_run(server); });
    obs_set_nix_platform(OBS_NIX_PLATFORM_WAYLAND);
    obs_set_nix_platform_display(display);
    base_set_log_handler(
        [](int level, const char *format, va_list args, void *) {
            if (level <= LOG_WARNING) {
                vfprintf(stderr, format, args);
                fputc('\n', stderr);
            }
        },
        nullptr);
    assert(obs_startup("en-US", nullptr, nullptr));
    fprintf(stderr, "SDK %s\n", obs_get_version_string());
    oms_register_capture();
    auto *output = obs_output_create("obs_multistream_capture", "repeated-stop", nullptr, nullptr);
    assert(output && oms_attach(output, &releases));
    obs_output_set_reconnect_settings(output, 0, 0);
    if (argc > 1 && argv[1][0] == 'f') {
        oms_signal_failure(output, OBS_OUTPUT_CONNECT_FAILED);
    } else {
        obs_output_force_stop(output);
    }
    if (argc > 1 && argv[1][0] != 's')
        obs_output_force_stop(output);
    assert(cancellations >= 1);
    fprintf(stderr, "entered obs_output_release\n");
    obs_output_release(output);
    assert(releases == 1);
    fprintf(stderr, "returned from obs_output_release\n");
    obs_shutdown();
    wl_display_terminate(server);
    worker.join();
    wl_display_disconnect(display);
    wl_display_destroy_clients(server);
    wl_display_destroy(server);
}
