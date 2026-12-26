// Blur behind a window through ext-background-effect-v1 (ADR 0026, #124).
// One window at a time: the save popup. Call from the Qt thread.
#pragma once

#include <cstdint>

#include <QtCore/QString>

#include "rust/cxx.h"

// Whether the compositor offers the protocol and has blur on right now.
bool compositor_blurs();

// Blurs behind the window with this objectName, in `rects` (x, y, width,
// height each, in logical pixels). Takes effect with the window's next frame.
void set_background_blur(const QString& window, rust::Slice<const std::int32_t> rects);

// Removes the blur. Call it before the window's surface goes away.
void clear_background_blur();
