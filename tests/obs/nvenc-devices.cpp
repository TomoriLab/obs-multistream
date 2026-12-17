#undef NDEBUG
#include "../../crates/obs-multistream-plugin/native/obs/nvenc_devices.cpp"

#include <algorithm>
#include <chrono>
#include <cstdio>
#include <QByteArray>
#include <QCryptographicHash>
#include <cassert>
#include <cstring>
#include <string>
#include <vector>

#if !defined(__APPLE__)
namespace {
struct FakeDev {
    std::string name;
    Uuid uuid{};
    std::string pci;
};
struct Mock {
    int count_override = -2;
    int init_rc = 0, count_rc = 0, get_rc = 0, name_rc = 0, uuid_rc = 0, pci_rc = 0, fail_at = -1;
    std::vector<FakeDev> devs{};
} g;
struct Entry {
    std::string name, id, selector;
};
struct Sink {
    std::vector<Entry> items;
    int cancel_after = -1;
};

Uuid make_uuid(unsigned char seed)
{
    Uuid u{};
    for (int i = 0; i < 16; ++i)
        u.bytes[i] = static_cast<char>((seed * 31u + i * 17u) & 0xFFu);
    u.bytes[0] = static_cast<char>(seed ? seed : 1);
    u.bytes[7] = '\0';
    return u;
}

std::string expected_id(const Uuid &u)
{
    QByteArray hex = QCryptographicHash::hash(QByteArray(u.bytes, 16), QCryptographicHash::Sha256).toHex();
    return "nv-" + hex.toStdString();
}

int index_from_handle(int dev)
{
    if (dev < 1000 || (dev - 1000) % 13 != 0)
        return -1;
    int idx = (dev - 1000) / 13;
    return (idx >= 0 && idx < static_cast<int>(g.devs.size())) ? idx : -1;
}

int copy_str(char *buf, int len, const std::string &src)
{
    if (!buf || len <= 0)
        return 1;
    std::size_t n =
        src.size() < static_cast<std::size_t>(len - 1) ? src.size() : static_cast<std::size_t>(len - 1);
    std::memcpy(buf, src.data(), n);
    buf[n] = '\0';
    return 0;
}

int OMS_CUDA_CALL cb_init(unsigned flags)
{
    return flags == 0 ? g.init_rc : 1;
}
int OMS_CUDA_CALL cb_count(int *out)
{
    if (!out)
        return 1;
    if (g.count_rc)
        return g.count_rc;
    *out = g.count_override != -2 ? g.count_override : static_cast<int>(g.devs.size());
    return 0;
}
int OMS_CUDA_CALL cb_get(int *dev, int ord)
{
    if (!dev)
        return 1;
    if (g.get_rc == 2) {
        *dev = -1;
        return 0;
    }
    if (g.get_rc == 3) {
        *dev = 1000;
        return 0;
    }
    if (g.get_rc && (g.fail_at < 0 || g.fail_at == ord))
        return g.get_rc;
    if (ord < 0 || ord >= static_cast<int>(g.devs.size()))
        return 1;
    *dev = 1000 + ord * 13;
    return 0;
}
int OMS_CUDA_CALL cb_name(char *buf, int len, int dev)
{
    int i = index_from_handle(dev);
    if (g.name_rc == 2) {
        std::memset(buf, 'X', static_cast<std::size_t>(len));
        return 0;
    }
    if (i < 0 || (g.name_rc && (g.fail_at < 0 || g.fail_at == i)))
        return g.name_rc ? g.name_rc : 1;
    return copy_str(buf, len, g.devs[i].name);
}
int OMS_CUDA_CALL cb_uuid(Uuid *out, int dev)
{
    int i = index_from_handle(dev);
    if (!out || i < 0 || (g.uuid_rc && (g.fail_at < 0 || g.fail_at == i)))
        return g.uuid_rc ? g.uuid_rc : 1;
    *out = g.devs[i].uuid;
    return 0;
}
int OMS_CUDA_CALL cb_pci(char *buf, int len, int dev)
{
    int i = index_from_handle(dev);
    if (i < 0 || (g.pci_rc && (g.fail_at < 0 || g.fail_at == i)))
        return g.pci_rc ? g.pci_rc : 1;
    return copy_str(buf, len, g.devs[i].pci);
}

bool collect(void *user, const char *name, const char *id, const char *sel)
{
    auto *s = static_cast<Sink *>(user);
    s->items.push_back({name ? name : "", id ? id : "", sel ? sel : ""});
    return s->cancel_after < 0 || static_cast<int>(s->items.size()) < s->cancel_after;
}

constexpr Driver kDrv{cb_init, cb_count, cb_get, cb_name, cb_uuid, cb_pci};

void expect_fail(const Mock &m, const Driver &drv = kDrv)
{
    g = m;
    Sink s;
    assert(enumerate(drv, collect, &s) == -1);
    assert(s.items.empty());
}
} // namespace

static void synthetic()
{
    { // Zero devices produces no callbacks and returns 0.
        g = {};
        Sink s;
        assert(enumerate(kDrv, collect, &s) == 0 && s.items.empty());
    }
    { // Valid UTF-8, duplicate PCI disambiguation, nontrivial handles, deterministic SHA256.
        Uuid u0 = make_uuid(1), u1 = make_uuid(2), u2 = make_uuid(3);
        g = {};
        g.devs = {{"SynthGPU A", u0, "0000:01:00.0"},
                  {"SynthGPU \xCE\xB1", u1, "0000:02:00.0"},
                  {"SynthGPU A", u2, "0000:03:00.0"}};
        Sink s;
        assert(enumerate(kDrv, collect, &s) == 3 && s.items.size() == 3);
        assert(s.items[0].name == "SynthGPU A (0000:01:00.0)" && s.items[0].id == expected_id(u0) &&
               s.items[0].selector == "0");
        assert(s.items[1].name == "SynthGPU \xCE\xB1" && s.items[1].id == expected_id(u1) &&
               s.items[1].selector == "1");
        assert(s.items[2].name == "SynthGPU A (0000:03:00.0)" && s.items[2].id == expected_id(u2) &&
               s.items[2].selector == "2");
        assert(s.items[0].id == "nv-612ce8eac2f7852aa2772a8cd08ae1cf20d507df637963bcc63189f6a60eb465");
        std::swap(g.devs[0], g.devs[2]);
        Sink reordered;
        assert(enumerate(kDrv, collect, &reordered) == 3);
        assert(reordered.items[0].id == s.items[2].id && reordered.items[0].selector == "0");
    }
    { // Max count (32) succeeds with distinct synthetic handles and ordinals.
        g = {};
        for (int i = 0; i < 32; ++i)
            g.devs.push_back(
                {"SynthGPU-" + std::to_string(i), make_uuid(static_cast<unsigned char>(i + 1)), ""});
        Sink s;
        assert(enumerate(kDrv, collect, &s) == 32 && s.items.size() == 32 && s.items[31].selector == "31");
    }
    assert(enumerate(kDrv, nullptr, nullptr) == -1);
    expect_fail({.count_override = -1});
    expect_fail({.count_override = 33});
    FakeDev ok{"SynthGPU A", make_uuid(10), "0000:01:00.0"};
    expect_fail({.devs = {ok, {"\xFF\xFE", make_uuid(11), "0000:02:00.0"}}});
    expect_fail({.devs = {ok, {"Synth\nGPU", make_uuid(11), "0000:02:00.0"}}});
    expect_fail({.devs = {ok, {"", make_uuid(11), "0000:02:00.0"}}});
    expect_fail({.devs = {ok, {std::string(129, 'X'), make_uuid(11), "0000:02:00.0"}}});
    expect_fail({.devs = {ok, {"SynthGPU B", Uuid{}, "0000:02:00.0"}}});
    expect_fail({.devs = {ok, {"SynthGPU B", ok.uuid, "0000:02:00.0"}}});
    expect_fail({.devs = {ok, {"SynthGPU A", make_uuid(11), ""}}});
    expect_fail({.devs = {ok, {"SynthGPU A", make_uuid(11), "0000:\x01"}}});
    expect_fail({.devs = {ok, {"SynthGPU A", make_uuid(11), "0000:01:00.0"}}});
    std::vector<FakeDev> dup{ok, {"SynthGPU A", make_uuid(11), "0000:02:00.0"}};
    expect_fail({.devs = {ok,
                          {"\xE2\x80\xAE"
                           "hidden",
                           make_uuid(11), "0000:02:00.0"}}});
    expect_fail({.devs = {ok,
                          {"\xE2\x81\xA7"
                           "hidden",
                           make_uuid(11), "0000:02:00.0"}}});
    expect_fail({.devs = {ok, {"   ", make_uuid(11), "0000:02:00.0"}}});
    expect_fail({.devs = {ok, {"SynthGPU A", make_uuid(11), "0000:ZZ:00.0"}}});
    expect_fail({.devs = {ok, {"SynthGPU A", make_uuid(11), "0000:01:00.8"}}});
    expect_fail({.devs = {ok, {"SynthGPU A", make_uuid(11), "0000:01:20.0"}}});
    expect_fail({.devs = {ok, dup[1], {"SynthGPU A (0000:01:00.0)", make_uuid(12), ""}}});
    expect_fail({.devs = {{std::string(114, 'X'), make_uuid(13), "0000:01:00.0"},
                          {std::string(114, 'X'), make_uuid(14), "0000:02:00.0"}}});
    expect_fail({.devs = {ok, {"SynthGPU A", make_uuid(11), "00000000:01:00.0"}}});
    expect_fail({.devs = {ok,
                          {"\xef\xbb\xbf"
                           "hidden",
                           make_uuid(13), ""}}});
    expect_fail({.devs = {ok, {"\xe2\x98", make_uuid(13), ""}}});
    expect_fail({.name_rc = 2, .devs = dup});
    expect_fail({.get_rc = 2, .devs = dup});
    expect_fail({.get_rc = 3, .devs = dup});
    expect_fail({.init_rc = 1, .devs = dup});
    expect_fail({.count_rc = 1, .devs = dup});
    expect_fail({.get_rc = 1, .fail_at = 1, .devs = dup});
    expect_fail({.name_rc = 1, .fail_at = 1, .devs = dup});
    expect_fail({.uuid_rc = 1, .fail_at = 1, .devs = dup});
    expect_fail({.pci_rc = 1, .fail_at = 1, .devs = dup});
    for (const auto missing : {&Driver::name, &Driver::pci}) {
        Driver driver = kDrv;
        driver.*missing = nullptr;
        expect_fail({.devs = dup}, driver);
    }
    auto missing = kDrv;
    missing.uuid = nullptr;
    expect_fail({.devs = dup}, missing);
    g = {.pci_rc = 1, .devs = {{std::string(128, 'X'), make_uuid(12), ""}}};
    Sink exactly;
    assert(enumerate(kDrv, collect, &exactly) == 1 && exactly.items.front().name.size() == 128);
    g = {.devs = dup};
    Sink cancel{{}, 1};
    assert(enumerate(kDrv, collect, &cancel) == -1 && cancel.items.size() == 1);
}

static void probe()
{
    using Clock = std::chrono::steady_clock;
    Sink first;
    std::vector<double> warm;
    double cold = 0;
    for (int run = 0; run <= 10; ++run) {
        Sink result;
        const auto start = Clock::now();
        const int count = oms_nvenc_devices(collect, &result);
        const double ms = std::chrono::duration<double, std::milli>(Clock::now() - start).count();
        assert(count > 0 && count <= 32 && count == static_cast<int>(result.items.size()));
        for (int i = 0; i < count; ++i) {
            const auto &device = result.items[i];
            assert(!device.name.empty() && device.name.size() <= 128);
            assert(device.id.size() == 67 && device.id.starts_with("nv-"));
            assert(device.id.find_first_not_of("0123456789abcdef", 3) == std::string::npos);
            assert(device.selector == std::to_string(i));
            if (run)
                assert(device.id == first.items.at(i).id && device.name == first.items.at(i).name);
        }
        if (run) {
            warm.push_back(ms);
        } else {
            first = std::move(result);
            cold = ms;
        }
    }
    std::sort(warm.begin(), warm.end());
    std::printf("CUDA devices=%zu first_ms=%.3f repeated_median_ms=%.3f repeated_max_ms=%.3f\n",
                first.items.size(), cold, (warm.at(4) + warm.at(5)) / 2, warm.back());
    if (first.items.size() == 1)
        std::printf("Model: %s\n", first.items.front().name.c_str());
    auto rejected = [](void *, const char *, const char *, const char *) -> bool { throw 1; };
    assert(oms_nvenc_devices(rejected, nullptr) == -1);
}
#endif

int main(int argc, char **argv)
{
#if defined(__APPLE__)
    (void)argc;
    (void)argv;
    assert(oms_nvenc_devices(nullptr, nullptr) == 0);
#else
    assert(oms_nvenc_devices(nullptr, nullptr) == -1);
    synthetic();
    std::puts("Synthetic CUDA discovery passed.");
    if (argc == 2 && std::string(argv[1]) == "--probe")
        probe();
    else {
        assert(argc == 1);
#if defined(__linux__)
        // Exercise search-path isolation even in CI without requiring an attached CUDA device.
        if (const auto library = openDriver())
            dlclose(library);
#endif
    }
#endif
}
