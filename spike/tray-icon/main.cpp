#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlComponent>
#include <QDebug>
int main(int argc, char **argv) {
    QGuiApplication app(argc, argv);
    app.setDesktopFileName("fyi.yoroi.Furikaerukoto");
    QQmlApplicationEngine engine;
    QObject::connect(&engine, &QQmlApplicationEngine::warnings, [](const QList<QQmlError> &w){ for (auto &e : w) qWarning() << e.toString(); });
    engine.load(QUrl::fromLocalFile(argv[1]));
    qInfo() << "roots" << engine.rootObjects().size() << "QApplication?" << app.inherits("QApplication");
    return app.exec();
}
