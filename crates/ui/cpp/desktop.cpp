#include "furikaerukoto-ui/cpp/desktop.h"

#include <QtCore/QMimeData>
#include <QtCore/QUrl>
#include <QtGui/QClipboard>
#include <QtGui/QDesktopServices>
#include <QtGui/QGuiApplication>

bool open_local_file(const QString& path)
{
    return QDesktopServices::openUrl(QUrl::fromLocalFile(path));
}

void copy_file_to_clipboard(const QString& path)
{
    auto* mime = new QMimeData();
    mime->setUrls({QUrl::fromLocalFile(path)});
    // The clipboard takes ownership of mime.
    QGuiApplication::clipboard()->setMimeData(mime);
}
