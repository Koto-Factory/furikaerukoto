#include "furikaerukoto-ui/cpp/layer_shell.h"

#include <cstring>

#include <QtGui/QGuiApplication>
#include <QtGui/qguiapplication_platform.h>

#include <wayland-client.h>

namespace {

void on_global(void* data, wl_registry*, uint32_t, const char* interface, uint32_t)
{
    if (std::strcmp(interface, "zwlr_layer_shell_v1") == 0) {
        *static_cast<bool*>(data) = true;
    }
}

void on_global_remove(void*, wl_registry*, uint32_t) { }

const wl_registry_listener listener = { on_global, on_global_remove };

} // namespace

bool compositor_has_layer_shell()
{
    auto* wayland = qGuiApp->nativeInterface<QNativeInterface::QWaylandApplication>();
    if (wayland == nullptr || wayland->display() == nullptr) {
        // Not a Wayland session (X11, offscreen): no layer-shell.
        return false;
    }
    wl_display* display = wayland->display();
    // One roundtrip on a queue of our own, so Qt's event queue is left alone.
    wl_event_queue* queue = wl_display_create_queue(display);
    auto* wrapped = static_cast<wl_display*>(wl_proxy_create_wrapper(display));
    wl_proxy_set_queue(reinterpret_cast<wl_proxy*>(wrapped), queue);
    wl_registry* registry = wl_display_get_registry(wrapped);
    bool found = false;
    wl_registry_add_listener(registry, &listener, &found);
    const bool ok = wl_display_roundtrip_queue(display, queue) >= 0;
    wl_registry_destroy(registry);
    wl_proxy_wrapper_destroy(wrapped);
    wl_event_queue_destroy(queue);
    return ok && found;
}
