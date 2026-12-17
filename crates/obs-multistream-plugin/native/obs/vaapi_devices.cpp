// The VAAPI plugin has already filtered this OBS property list for H.264 support.
#include <obs-module.h>

using DeviceCallback = bool (*)(void *, const char *, const char *, const char *);

#if defined(__linux__)
#include <QByteArray>
#include <QCryptographicHash>
#include <QFile>
#include <QFileInfo>
#include <memory>
#include <optional>
#include <sys/stat.h>

namespace
{
struct RenderNode {
    QByteArray selector;
    QByteArray slot;
    QByteArray vendor;
    QByteArray identity;
};

bool allowed_render_path(const QByteArray &path)
{
    const QByteArray prefix("/dev/dri/renderD");
    if (!path.startsWith(prefix))
        return false;
    const auto suffix = path.sliced(prefix.size());
    bool parsed = false;
    const auto value = suffix.toUShort(&parsed);
    return parsed && value >= 128 && suffix == QByteArray::number(value);
}

QByteArray attribute(const QString &path)
{
    QFile file(path);
    return file.open(QIODevice::ReadOnly) ? file.read(128).trimmed() : QByteArray();
}

std::optional<RenderNode> render_node(const char *value)
{
    if (!value || !QByteArray(value).startsWith("/dev/dri/"))
        return std::nullopt;
    // OBS may give a PCI by-path symlink. Only the verified character device is ever
    // passed to an encoder, never a path read from a profile or the settings process.
    const auto path = QFileInfo(QString::fromUtf8(value)).canonicalFilePath().toUtf8();
    struct stat status{};
    if (!allowed_render_path(path) || stat(path.constData(), &status) != 0 || !S_ISCHR(status.st_mode))
        return std::nullopt;
    const auto device = QFileInfo(QStringLiteral("/sys/class/drm/") +
                                  QFileInfo(QString::fromUtf8(path)).fileName() + QStringLiteral("/device"))
                            .canonicalFilePath();
    if (!device.startsWith(QStringLiteral("/sys/devices/")))
        return std::nullopt;
    const auto vendor = attribute(device + QStringLiteral("/vendor"));
    const auto model = attribute(device + QStringLiteral("/device"));
    if (vendor.isEmpty() || model.isEmpty())
        return std::nullopt;
    // The location stays stable if the kernel assigns a different render node on reboot.
    const auto identity = device.toUtf8() + '|' + vendor + '|' + model + '|' +
                          attribute(device + QStringLiteral("/subsystem_device")) + '|' +
                          attribute(device + QStringLiteral("/unique_id"));
    return RenderNode{path, QFileInfo(device).fileName().toUtf8(), vendor, identity};
}

QByteArray fallback(const RenderNode &node)
{
    const auto vendor = node.vendor == "0x8086" ? "Intel" : node.vendor == "0x1002" ? "AMD" : "VAAPI";
    return QByteArray(vendor) + " GPU (" + node.slot + ')';
}

template <class Resolve>
int visit_devices(obs_properties_t *props, DeviceCallback add, void *user, Resolve resolve)
{
    auto *list = obs_properties_get(props, "vaapi_device");
    if (!list || obs_property_get_type(list) != OBS_PROPERTY_LIST ||
        obs_property_list_format(list) != OBS_COMBO_FORMAT_STRING)
        return 0;
    const auto count = obs_property_list_item_count(list);
    if (count > 32)
        return -1;
    int accepted = 0;
    for (size_t i = 0; i < count; ++i) {
        if (obs_property_list_item_disabled(list, i))
            continue;
        const auto *value = obs_property_list_item_string(list, i);
        const auto node = value ? resolve(value) : std::nullopt;
        if (!node)
            continue;
        const auto id =
            "va-" + QCryptographicHash::hash(node->identity, QCryptographicHash::Sha256).toHex();
        auto name = QByteArray(obs_property_list_item_name(list, i)).trimmed();
        if (name.contains("/dev/") || name.isEmpty() || name.size() > 96)
            name = fallback(*node);
        else if (count > 1) {
            for (size_t j = 0; j < count; ++j) {
                if (j != i && !obs_property_list_item_disabled(list, j) &&
                    name == QByteArray(obs_property_list_item_name(list, j)).trimmed()) {
                    name += " (" + node->slot + ')';
                    break;
                }
            }
        }
        if (!add(user, name.constData(), id.constData(), node->selector.constData()))
            return -1;
        ++accepted;
    }
    return accepted;
}
} // namespace
#endif

extern "C" int oms_vaapi_devices(const char *encoder, DeviceCallback add, void *user) noexcept
{
#if defined(__linux__)
    if (!encoder || !add || !user)
        return -1;
    try {
        std::unique_ptr<obs_properties_t, decltype(&obs_properties_destroy)> props(
            obs_get_encoder_properties(encoder), obs_properties_destroy);
        return props ? visit_devices(props.get(), add, user, render_node) : -1;
    } catch (...) {
        return -1;
    }
#else
    (void)encoder;
    (void)add;
    (void)user;
    return 0;
#endif
}
