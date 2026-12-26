#include "furikaerukoto-ui/cpp/screens.h"

#include <QtGui/QGuiApplication>
#include <QtGui/QScreen>

namespace {

QScreen* screen_at(std::int32_t index)
{
    return QGuiApplication::screens().value(index, nullptr);
}

} // namespace

std::int32_t screen_count()
{
    return static_cast<std::int32_t>(QGuiApplication::screens().size());
}

QString screen_name(std::int32_t index)
{
    const auto* screen = screen_at(index);
    return screen ? screen->name() : QString();
}

QString screen_model(std::int32_t index)
{
    const auto* screen = screen_at(index);
    return screen ? screen->model() : QString();
}

QRect screen_geometry(std::int32_t index)
{
    const auto* screen = screen_at(index);
    return screen ? screen->geometry() : QRect();
}
