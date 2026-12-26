// The desktop's screens, for naming the recorded one (ADR 0029). GUI thread
// only.
#pragma once

#include <QtCore/QRect>
#include <QtCore/QString>

#include <cstdint>

// How many screens there are; the others take 0 to one less than that.
std::int32_t screen_count();

// The output's name, such as DP-1.
QString screen_name(std::int32_t index);

// The model as the screen reports it; may be empty.
QString screen_model(std::int32_t index);

// Position and size in the desktop's layout.
QRect screen_geometry(std::int32_t index);
