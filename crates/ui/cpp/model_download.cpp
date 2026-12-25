#include "furikaerukoto-ui/cpp/model_download.h"

#include <QtCore/QUrl>
#include <QtNetwork/QNetworkAccessManager>
#include <QtNetwork/QNetworkReply>
#include <QtNetwork/QNetworkRequest>

#include "furikaerukoto-ui/src/wake_bridge.cxxqt.h"

namespace {

// Without a byte for this long the download has failed.
constexpr int STALLED_MS = 30'000;

QString reason(const QNetworkReply& reply)
{
    const int status = reply.attribute(QNetworkRequest::HttpStatusCodeAttribute).toInt();
    if (status >= 400) {
        return QStringLiteral("the server answered with error %1").arg(status);
    }
    if (reply.error() == QNetworkReply::OperationCanceledError) {
        // Only the timeout: a stopped download reports nothing.
        return QStringLiteral("the server stopped sending");
    }
    return reply.errorString();
}

} // namespace

void start_model_download(WakeModel& model, const QString& url)
{
    stop_model_download(model);
    // One for each download: it holds connections open and keeps threads.
    auto* network = new QNetworkAccessManager(&model);
    QNetworkRequest request { QUrl(url) };
    request.setAttribute(
        QNetworkRequest::RedirectPolicyAttribute, QNetworkRequest::NoLessSafeRedirectPolicy);
    request.setHeader(QNetworkRequest::UserAgentHeader, QStringLiteral("furikaerukoto"));
    request.setTransferTimeout(STALLED_MS);
    QNetworkReply* reply = network->get(request);
    QObject::connect(reply, &QNetworkReply::readyRead, &model, [&model, reply]() {
        // The body of an error page is not the model.
        if (reply->attribute(QNetworkRequest::HttpStatusCodeAttribute).toInt() == 200) {
            model.arrived(reply->readAll());
        }
    });
    QObject::connect(reply, &QNetworkReply::finished, &model, [&model, reply, network]() {
        network->deleteLater();
        model.ended(reply->error() == QNetworkReply::NoError ? QString() : reason(*reply));
    });
}

void stop_model_download(WakeModel& model)
{
    const auto networks =
        model.findChildren<QNetworkAccessManager*>(QString(), Qt::FindDirectChildrenOnly);
    for (auto* network : networks) {
        for (auto* reply : network->findChildren<QNetworkReply*>()) {
            reply->disconnect(&model);
            reply->abort();
        }
        network->deleteLater();
    }
}
