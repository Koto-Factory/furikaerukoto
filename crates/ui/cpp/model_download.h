// Downloading the wake phrase's model (#110, ADR 0024): cxx-qt-lib has no
// Qt Network.
#pragma once

#include <QtCore/QString>

class WakeModel;

// Gets `url` (HTTPS only, also after redirects) and calls `arrived` for every
// piece and `ended` once, on the Qt thread. Stops a download still running.
void start_model_download(WakeModel& model, const QString& url);
// Stops the download; `model` hears nothing more of it.
void stop_model_download(WakeModel& model);
