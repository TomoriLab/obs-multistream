// Test the SDK list contract with synthetic render nodes. No display or GPU is opened.
#include "../../crates/obs-multistream-plugin/native/obs/vaapi_devices.cpp"
#include <cassert>

namespace
{
struct Result {
    QByteArray label;
    QByteArray identity;
    QByteArray selector;
    int count = 0;
};

bool collect(void *user, const char *name, const char *id, const char *selector)
{
    auto *result = static_cast<Result *>(user);
    result->label = name;
    result->identity = id;
    result->selector = selector;
    ++result->count;
    return true;
}

std::optional<RenderNode> resolve(const char *value)
{
    if (QByteArray(value) == "missing")
        return std::nullopt;
    return RenderNode{"/dev/dri/renderD130", "0000:06:00.0", "0x8086", "test-identity"};
}
} // namespace

int main()
{
    assert(!allowed_render_path("/dev/dri/card0"));
    assert(!allowed_render_path("/tmp/renderD130"));
    assert(!allowed_render_path("/dev/dri/renderD0"));
    assert(!allowed_render_path("/dev/dri/renderD0130"));
    assert(!allowed_render_path("/dev/dri/renderD130/../card0"));
    assert(allowed_render_path("/dev/dri/renderD130"));
    assert(!render_node("/etc/passwd"));
    auto *props = obs_properties_create();
    Result result;
    assert(visit_devices(props, collect, &result, resolve) == 0);
    auto *property = obs_properties_add_list(props, "vaapi_device", "Card", OBS_COMBO_TYPE_LIST,
                                             OBS_COMBO_FORMAT_STRING);
    obs_property_list_add_string(property, "unplugged", "missing");
    obs_property_list_add_string(property, "not usable", "disabled");
    obs_property_list_item_disable(property, 1, true);
    obs_property_list_add_string(property, "Intel Arc A770", "valid");
    assert(visit_devices(props, collect, &result, resolve) == 1);
    assert(result.count == 1 && result.label == "Intel Arc A770");
    assert(result.selector == "/dev/dri/renderD130");
    assert(result.identity.startsWith("va-") && result.identity.size() == 67);
    assert(!result.identity.contains("test-identity"));
    obs_property_list_clear(property);
    obs_property_list_add_string(property, "Card0: /dev/dri/renderD130", "valid");
    Result fallback;
    assert(visit_devices(props, collect, &fallback, resolve) == 1);
    assert(fallback.label.contains("Intel") && !fallback.label.contains("/dev/dri"));
    assert(fallback.identity == result.identity);
    obs_properties_destroy(props);
}
