// Downloading the wake phrases' models and asking for newer ones (#110, #122,
// ADRs 0024 and 0025): cxx-qt-lib has no Qt Network.
#pragma once

#include <QtCore/QString>

class WakeModel;
class WakePhrases;

// Gets `url` (HTTPS only, also after redirects) and calls `arrived` for every
// piece and `ended` once, on the Qt thread. Stops a download still running.
void start_model_download(WakeModel& model, const QString& url);
// Stops the download; `model` hears nothing more of it.
void stop_model_download(WakeModel& model);
// Gets the list of releases at `url` from GitHub's API and calls `asset` for
// every file of every release and then `checked` once, on the Qt thread.
void start_release_check(WakePhrases& phrases, const QString& url);
