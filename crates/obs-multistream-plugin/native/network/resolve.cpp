// This lookup runs on the per-output worker, never on the OBS GUI thread.
#include <QDeadlineTimer>
#include <QEventLoop>
#include <QHostInfo>
#include <QTimer>
#include <cstring>

extern "C" int oms_resolve(const char *host, const void *token, bool (*cancelled)(const void *),
                           char *output, size_t capacity) noexcept
{
    if (!host || !token || !cancelled || !output || capacity < 2 || cancelled(token))
        return -1;

    QByteArray addresses;
    QDeadlineTimer deadline(5000);
    QEventLoop loop;
    QTimer poll;
    bool done = false;
    const int id = QHostInfo::lookupHost(QString::fromUtf8(host), &loop, [&](const QHostInfo &info) {
        int count = 0;
        for (const auto &address : info.addresses()) {
            if (count++ >= 8)
                break;
            if (!addresses.isEmpty())
                addresses.append(',');
            addresses.append(address.toString().toUtf8());
        }
        done = true;
        loop.quit();
    });
    if (id < 0)
        return -1;

    QObject::connect(&poll, &QTimer::timeout, &loop, [&] {
        if (cancelled(token) || deadline.hasExpired())
            loop.quit();
    });
    poll.start(40);
    if (!done)
        loop.exec();
    if (!done)
        QHostInfo::abortHostLookup(id);
    if (!done || cancelled(token) || addresses.isEmpty() || size_t(addresses.size()) >= capacity)
        return -1;
    std::memcpy(output, addresses.constData(), size_t(addresses.size()) + 1);
    return int(addresses.size());
}
