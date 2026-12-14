// Whether the compositor offers layer-shell (ADR 0008, 0013, #70).
// layer-shell-qt has no API for this: without the protocol it only logs a
// warning and the overlay opens as an ordinary window.
#pragma once

bool compositor_has_layer_shell();
