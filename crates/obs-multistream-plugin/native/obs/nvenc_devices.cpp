// The driver inventory is queried on a worker. It never creates a CUDA context or an encoder.
#if defined(__APPLE__)
extern "C" int oms_nvenc_devices(bool (*)(void *, const char *, const char *, const char *), void *) noexcept
{
    return 0;
}
#else

#if defined(_WIN32)
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#define OMS_CUDA_CALL WINAPI
#else
#include <dlfcn.h>
#define OMS_CUDA_CALL
#endif

#include <QChar>
#include <QByteArray>
#include <QByteArrayView>
#include <QCryptographicHash>
#include <QList>
#include <QScopeGuard>
#include <QString>
#include <algorithm>
#include <array>
#include <bit>
#include <climits>
#include <cstdlib>
#include <iterator>
#include <string>
#include <string_view>

namespace {
using Add = bool (*)(void *, const char *, const char *, const char *);
struct Uuid {
    char bytes[16];
};

// These signatures match the CUDA Driver API. The optional driver is the only NVIDIA component used.
struct Driver {
    int(OMS_CUDA_CALL *init)(unsigned);
    int(OMS_CUDA_CALL *count)(int *);
    int(OMS_CUDA_CALL *get)(int *, int);
    int(OMS_CUDA_CALL *name)(char *, int, int);
    int(OMS_CUDA_CALL *uuid)(Uuid *, int);
    int(OMS_CUDA_CALL *pci)(char *, int, int);
};

constexpr int MaxDevices = 32;
constexpr int MaxLabel = 128;

template <int Limit> QByteArray readText(decltype(Driver::name) read, int device)
{
    // The extra byte catches driver-side truncation at the supplied length.
    std::array<char, Limit + 2> buffer;
    buffer.fill(char(0xff));
    if (!read || read(buffer.data(), int(buffer.size()), device) != 0)
        return {};
    const auto length = std::find(buffer.begin(), buffer.end(), '\0') - buffer.begin();
    if (length <= 0 || length > Limit)
        return {};
    return QByteArray(buffer.data(), length);
}

bool validModel(const QByteArray &bytes)
{
    const QString name = QString::fromUtf8(bytes);
    if (name.toUtf8() != bytes || name.trimmed().isEmpty())
        return false;
    for (char32_t cp : name.toUcs4()) {
        const auto category = QChar::category(cp);
        if (category == QChar::Other_Control || category == QChar::Other_Format ||
            category == QChar::Separator_Line || category == QChar::Separator_Paragraph)
            return false;
    }
    return true;
}

QByteArray busId(const Driver &driver, int device)
{
    QByteArray bus = readText<16>(driver.pci, device).toLower();
    if (bus.size() == 16 && bus.startsWith("0000"))
        bus.remove(0, 4);
    if (bus.size() != 12 && bus.size() != 16)
        return {};
    const auto domain = bus.size() - 8;
    if (bus.at(domain) != ':' || bus.at(domain + 3) != ':' || bus.at(domain + 6) != '.' ||
        bus.at(domain + 4) > '1' || bus.back() > '7')
        return {};
    for (qsizetype i = 0; i < bus.size(); ++i) {
        if (i == domain || i == domain + 3 || i == domain + 6)
            continue;
        const char c = bus.at(i);
        if (!(c >= '0' && c <= '9') && !(c >= 'a' && c <= 'f'))
            return {};
    }
    return bus;
}

QByteArray identity(const Driver &driver, int device)
{
    Uuid raw{};
    const auto wipe = qScopeGuard([&] {
        volatile char *bytes = raw.bytes;
        for (std::size_t i = 0; i < sizeof(raw.bytes); ++i)
            bytes[i] = 0;
    });
    if (driver.uuid(&raw, device) != 0 ||
        std::all_of(std::begin(raw.bytes), std::end(raw.bytes), [](char b) { return b == 0; }))
        return {};
    const QByteArrayView bytes(raw.bytes, sizeof(raw.bytes));
    return "nv-" + QCryptographicHash::hash(bytes, QCryptographicHash::Sha256).toHex();
}

int enumerate(const Driver &driver, Add add, void *user)
{
    if (!add || !driver.init || !driver.count || !driver.get || !driver.name || !driver.uuid ||
        driver.init(0) != 0)
        return -1;
    int count = -1;
    if (driver.count(&count) != 0 || count < 0 || count > MaxDevices)
        return -1;

    struct Device {
        int handle = -1;
        QByteArray model, id, label;
    };
    std::array<Device, MaxDevices> devices;
    // Validate the entire snapshot before publishing any rows to the caller.
    for (int i = 0; i < count; ++i) {
        auto &row = devices[i];
        if (driver.get(&row.handle, i) != 0 || row.handle < 0)
            return -1;
        row.model = readText<MaxLabel>(driver.name, row.handle);
        row.id = identity(driver, row.handle);
        if (!validModel(row.model) || row.id.isEmpty())
            return -1;
        for (int j = 0; j < i; ++j)
            if (devices[j].id == row.id || devices[j].handle == row.handle)
                return -1;
    }
    for (int i = 0; i < count; ++i) {
        auto &row = devices[i];
        row.label = row.model;
        const auto matches = std::count_if(devices.begin(), devices.begin() + count,
                                           [&](const Device &other) { return row.model == other.model; });
        if (matches > 1) {
            const auto bus = busId(driver, row.handle);
            if (bus.isEmpty())
                return -1;
            row.label += " (" + bus + ")";
        }
        if (row.label.size() > MaxLabel)
            return -1;
        for (int j = 0; j < i; ++j)
            if (devices[j].label == row.label)
                return -1;
    }
    for (int i = 0; i < count; ++i) {
        const auto &row = devices[i];
        // OBS expects the CUDA ordinal. The opaque CUdevice handle is only for driver calls.
        if (!add(user, row.label.constData(), row.id.constData(), QByteArray::number(i).constData()))
            return -1;
    }
    return count;
}

#if defined(_WIN32)
using Library = HMODULE;

Library openDriver()
{
    std::array<wchar_t, MAX_PATH> path{};
    const auto length = GetSystemDirectoryW(path.data(), UINT(path.size()));
    if (!length || length >= path.size())
        return nullptr;
    const auto file = std::wstring(path.data(), length) + L"\\nvcuda.dll";
    return LoadLibraryExW(file.c_str(), nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
}
#else
using Library = void *;

Library openDriver()
{
    // Avoid bare sonames, the process working directory and user-supplied search paths.
    constexpr const char *paths[] = {
#if defined(__x86_64__)
        "/usr/lib/x86_64-linux-gnu/libcuda.so.1",
        "/lib/x86_64-linux-gnu/libcuda.so.1",
        "/usr/lib/wsl/lib/libcuda.so.1",
#elif defined(__aarch64__)
        "/usr/lib/aarch64-linux-gnu/libcuda.so.1",
        "/usr/lib/aarch64-linux-gnu/tegra/libcuda.so.1",
        "/lib/aarch64-linux-gnu/libcuda.so.1",
#endif
        "/usr/lib64/libcuda.so.1",
        "/usr/lib64/nvidia/libcuda.so.1",
        "/usr/lib/libcuda.so.1",
        "/lib64/libcuda.so.1",
    };
    std::array<char, PATH_MAX> absolute{};
    for (const auto path : paths) {
        if (!realpath(path, absolute.data()))
            continue;
        const std::string_view file(absolute.data());
        if (!file.starts_with("/usr/lib/") && !file.starts_with("/usr/lib64/") &&
            !file.starts_with("/lib/") && !file.starts_with("/lib64/"))
            continue;
        if (auto library = dlopen(absolute.data(), RTLD_NOW | RTLD_LOCAL))
            return library;
    }
    return nullptr;
}
#endif

template <typename Function> Function resolve(Library handle, const char *symbol)
{
#if defined(_WIN32)
    const auto address = GetProcAddress(handle, symbol);
#else
    const auto address = dlsym(handle, symbol);
#endif
    return address ? std::bit_cast<Function>(address) : nullptr;
}
} // namespace

extern "C" int oms_nvenc_devices(Add add, void *user) noexcept
{
    if (!add)
        return -1;
    try {
        const auto handle = openDriver();
        if (!handle)
            return -1;
        const auto release = qScopeGuard([handle] {
#if defined(_WIN32)
            FreeLibrary(handle);
#else
            dlclose(handle);
#endif
        });
        Driver driver{
            resolve<decltype(Driver::init)>(handle, "cuInit"),
            resolve<decltype(Driver::count)>(handle, "cuDeviceGetCount"),
            resolve<decltype(Driver::get)>(handle, "cuDeviceGet"),
            resolve<decltype(Driver::name)>(handle, "cuDeviceGetName"),
            resolve<decltype(Driver::uuid)>(handle, "cuDeviceGetUuid_v2"),
            resolve<decltype(Driver::pci)>(handle, "cuDeviceGetPCIBusId"),
        };
        if (!driver.uuid)
            driver.uuid = resolve<decltype(Driver::uuid)>(handle, "cuDeviceGetUuid");
        return enumerate(driver, add, user);
    } catch (...) {
        return -1;
    }
}
#endif
