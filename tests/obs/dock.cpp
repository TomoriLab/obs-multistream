// The mock frontend owns the dock and menu actions, as the native OBS frontend does.
#include <obs-module.h>
#include <obs-frontend-api.h>
#include <QAction>
#include <QApplication>
#include <QAccessible>
#include <QInputMethod>
#include <QCheckBox>
#include <QDialog>
#include <QDir>
#include <QLabel>
#include <QFile>
#include <QJsonArray>
#include <QJsonDocument>
#include <QLineEdit>
#include <QPointer>
#include <QPushButton>
#include <QScrollArea>
#include <QScrollBar>
#include <QShortcut>
#include <QTest>
#include <algorithm>
#include <cassert>
#include <cstdarg>
#include <string>
#include <vector>

extern "C" uint32_t oms_api_version() noexcept;
extern "C" bool oms_init() noexcept;
extern "C" void oms_display(const char *) noexcept;
extern "C" void oms_prompt(uint64_t, const char *, const char *, bool, bool, bool = false) noexcept;
extern "C" void oms_cancel_prompt() noexcept;
extern "C" void oms_confirm_forget(uint64_t, const char *, const char *) noexcept;
extern "C" void oms_detach() noexcept;

static QWidget *testMain;
static QWidget *testDock;
static obs_frontend_event_cb testCallback;
static bool allowRegistration;
static int ticks;
static std::vector<int> events;
struct OutputAction {
    std::string id;
    bool start;
    uint64_t epoch, serial, revision;
};
struct KeyReply {
    uint64_t token;
    int mode;
    std::string key, password;
};
static std::vector<OutputAction> actions;
static std::vector<KeyReply> replies;

static QString dock_title;
static QHash<QByteArray, QByteArray> catalog;

// The production function reads static UTF-8 strings from the Rust translation module.
extern "C" const char *oms_tr(const char *key) noexcept
{
    auto value = catalog.constFind(key);
    assert(value != catalog.cend());
    return value.value().constData();
}

void loadCatalog(const char *path)
{
    QFile file(QString::fromUtf8(path));
    assert(file.open(QIODevice::ReadOnly));
    auto decode = [](QByteArray bytes) {
        auto row = QJsonDocument::fromJson("[" + bytes + "]").array();
        assert(row.size() == 1 && row.first().isString() && !row.first().toString().isEmpty());
        return row.first().toString().toUtf8();
    };
    while (!file.atEnd()) {
        const auto line = file.readLine();
        if (!line.startsWith("msgid \"dock."))
            continue;
        const auto key = decode(line.mid(6));
        const auto translated = file.readLine();
        assert(translated.startsWith("msgstr ") && !catalog.contains(key));
        catalog.insert(key, decode(translated.mid(7)));
    }
    assert(!catalog.isEmpty());
}

extern "C" void oms_event(int code) noexcept
{
    events.push_back(code);
}
extern "C" void oms_tick() noexcept
{
    ++ticks;
}
extern "C" void oms_action(const char *id, bool start, uint64_t epoch, uint64_t serial, uint64_t revision) noexcept
{
    actions.push_back({id, start, epoch, serial, revision});
}
extern "C" void oms_key_reply(uint64_t token, int mode, const char *key, const char *password) noexcept
{
    replies.push_back({token, mode, key ? key : "", password ? password : ""});
}
extern "C" void blog(int, const char *, ...)
{
}
extern "C" void *obs_frontend_get_main_window(void)
{
    return testMain;
}
extern "C" void *obs_frontend_add_tools_menu_qaction(const char *name)
{
    return new QAction(QString::fromUtf8(name), testMain);
}
extern "C" bool obs_frontend_add_dock_by_id(const char *id, const char *title, void *widget)
{
    assert(std::string(id) == "obs-multistream-control");
    if (!allowRegistration || testDock)
        return false;
    dock_title = QString::fromUtf8(title);
    testDock = static_cast<QWidget *>(widget);
    return true;
}
extern "C" void obs_frontend_remove_dock(const char *id)
{
    assert(std::string(id) == "obs-multistream-control");
    delete testDock;
    testDock = nullptr;
}
extern "C" void obs_frontend_add_event_callback(obs_frontend_event_cb callback, void *)
{
    assert(!testCallback);
    testCallback = callback;
}
extern "C" void obs_frontend_remove_event_callback(obs_frontend_event_cb callback, void *)
{
    assert(testCallback == callback);
    testCallback = nullptr;
}
void testKeySafety(QWidget *owner)
{
    auto pump = []() {
        QCoreApplication::processEvents();
        QCoreApplication::processEvents();
    };
    auto findDialog = []() { return testMain->findChild<QDialog *>(QStringLiteral("oms-credentials")); };
    // Unsanitized markup in status fields must render strictly as plain text.
    oms_display(
        R"({"epoch":"1","serial":"1","revision":"1","notice":"<b>fake</b>","items":[{"name":"<b>fake</b>","protocol":"RTMPS","linked":true,"row":{"id":"a","state":"live","detail":"<b>fake</b>","has_key":true,"pending":false,"kbps":1200,"drops":0}}]})");
    pump();
    bool sawMarkupLabel = false;
    for (QLabel *label : owner->findChildren<QLabel *>()) {
        if (label->text().contains(QStringLiteral("<b>fake</b>"))) {
            assert(label->textFormat() == Qt::PlainText);
            sawMarkupLabel = true;
        }
    }
    assert(sawMarkupLabel);
    // RTMP prompts must omit the password field and reject control characters.
    replies.clear();
    oms_prompt(10, "Studio", "rtmps://example/app", false, false);
    pump();
    QPointer<QDialog> dialog(findDialog());
    assert(dialog && !dialog->findChild<QLineEdit *>(QStringLiteral("oms-password")));
    auto *keyInput = dialog->findChild<QLineEdit *>(QStringLiteral("oms-key"));
    auto *acceptButton = dialog->findChild<QPushButton *>(QStringLiteral("oms-accept"));
    auto *cancelButton = dialog->findChild<QPushButton *>(QStringLiteral("oms-cancel"));
    assert(keyInput && acceptButton && cancelButton);
    keyInput->setText(QStringLiteral("bad\nkey\x01"));
    acceptButton->click();
    pump();
    assert(replies.empty());
    // Cancelling a dialog must emit mode 0 exactly once with empty credentials.
    cancelButton->click();
    pump();
    if (dialog)
        dialog->reject();
    pump();
    assert(replies.size() == 1 && replies[0].token == 10 && replies[0].mode == 0);
    assert(replies[0].key.empty() && replies[0].password.empty());
    // Default acceptance stores in the OS keychain (mode 1); unchecking uses session (mode 2).
    replies.clear();
    oms_prompt(11, "Studio", "rtmps://example/app", false, false);
    pump();
    dialog = findDialog();
    auto *saveCheck = dialog->findChild<QCheckBox *>(QStringLiteral("oms-save"));
    assert(saveCheck && saveCheck->isChecked());
    dialog->findChild<QLineEdit *>(QStringLiteral("oms-key"))->setText(QStringLiteral("rtmp-key"));
    dialog->findChild<QPushButton *>(QStringLiteral("oms-accept"))->click();
    pump();
    assert(replies.size() == 1 && replies[0].token == 11 && replies[0].mode == 1 && replies[0].key == "rtmp-key" &&
           replies[0].password.empty());
    replies.clear();
    oms_prompt(12, "Studio", "rtmps://example/app", false, false);
    pump();
    dialog = findDialog();
    dialog->findChild<QCheckBox *>(QStringLiteral("oms-save"))->setChecked(false);
    dialog->findChild<QLineEdit *>(QStringLiteral("oms-key"))->setText(QStringLiteral("session-key"));
    dialog->findChild<QPushButton *>(QStringLiteral("oms-accept"))->click();
    pump();
    assert(replies.size() == 1 && replies[0].token == 12 && replies[0].mode == 2 &&
           replies[0].key == "session-key");
    // Encrypted SRT prompts must collect both Stream ID and passphrase.
    replies.clear();
    oms_prompt(13, "SRT", "srt://example:9000", true, true);
    pump();
    dialog = findDialog();
    auto *passwordInput = dialog->findChild<QLineEdit *>(QStringLiteral("oms-password"));
    assert(passwordInput != nullptr);
    dialog->findChild<QLineEdit *>(QStringLiteral("oms-key"))->setText(QStringLiteral("srt-stream-id"));
    passwordInput->setText(QStringLiteral("srt-passphrase"));
    dialog->findChild<QPushButton *>(QStringLiteral("oms-accept"))->click();
    pump();
    assert(replies.size() == 1 && replies[0].token == 13 && replies[0].mode == 1 &&
           replies[0].key == "srt-stream-id" && replies[0].password == "srt-passphrase");
    // Host cancellation and stop/profile transitions must dismiss silently without callbacks.
    replies.clear();
    oms_prompt(14, "Studio", "rtmps://example/app", false, false);
    pump();
    oms_cancel_prompt();
    pump();
    assert(replies.empty());
    oms_prompt(15, "Studio", "rtmps://example/app", false, false);
    pump();
    if (auto *stopButton = owner->findChild<QPushButton *>(QStringLiteral("oms-stop")))
        stopButton->click();
    oms_cancel_prompt();
    pump();
    assert(replies.empty());
}

void testLocalizedControls()
{
    auto tr = [](const char *key) { return QString::fromUtf8(oms_tr(key)); };
    auto pump = []() {
        QCoreApplication::processEvents();
        QCoreApplication::processEvents();
    };
    auto hasText = [](QWidget *root, const QString &needle) {
        for (QLabel *label : root->findChildren<QLabel *>()) {
            if (label->text().contains(needle))
                return true;
        }
        return false;
    };

    assert(dock_title == tr("dock.title"));
    const auto menus = testMain->findChildren<QAction *>();
    assert(menus.size() == 2);
    assert(menus[0]->text() == tr("dock.open_menu") && menus[0]->text().contains(QLatin1Char('&')));
    assert(menus[1]->text() == tr("dock.stop_menu"));
    assert(testDock->findChild<QPushButton *>("oms-settings")->text() == tr("dock.settings"));
    assert(testDock->findChild<QPushButton *>("oms-stop")->text() == tr("dock.stop_all"));

    oms_display(
        R"({"epoch":"9","serial":"1","revision":"1","notice":"RawNotice","items":[)"
        R"({"name":"TargetA","protocol":"RTMPS","linked":true,"row":{"id":"a","state":"idle","detail":"RawDetailA","has_key":true,"pending":false,"kbps":0,"drops":0}},)"
        R"({"name":"TargetB","protocol":"RTMP","linked":false,"row":{"id":"b","state":"live","detail":"RawDetailB","has_key":true,"pending":true,"kbps":2500,"drops":0}},)"
        R"({"name":"TargetC","protocol":"SRT","linked":true,"row":{"id":"c","state":"starting","detail":"","has_key":true,"pending":false,"kbps":0,"drops":0}},)"
        R"({"name":"TargetD","protocol":"RTMPS","linked":true,"row":{"id":"d","state":"retry","detail":"","has_key":true,"pending":false,"kbps":0,"drops":0}},)"
        R"({"name":"TargetE","protocol":"RTMPS","linked":true,"row":{"id":"e","state":"stopping","detail":"","has_key":true,"pending":false,"kbps":0,"drops":0}},)"
        R"({"name":"TargetF","protocol":"RTMPS","linked":true,"row":{"id":"f","state":"failed","detail":"","has_key":true,"pending":false,"kbps":0,"drops":0}}]})");
    pump();
    for (const char *key : {"dock.idle", "dock.live", "dock.connecting", "dock.retry", "dock.stopping",
                            "dock.failed", "dock.linked", "dock.independent", "dock.unencrypted", "dock.pending"})
        assert(hasText(testDock, tr(key)));
    assert(hasText(testDock, QStringLiteral("RawNotice")) && hasText(testDock, QStringLiteral("TargetA")));
    assert(hasText(testDock, tr("dock.estimate").arg(1).arg(6).arg(2.50, 0, 'f', 2)));
    assert(testDock->findChild<QPushButton *>("oms-output-a")->accessibleName() ==
           tr("dock.accessible_action").arg(QStringLiteral("TargetA"), tr("dock.start")));
    assert(hasText(testDock, QStringLiteral("TargetB")) && hasText(testDock, QStringLiteral("RawDetailA")));
    assert(testDock->findChild<QPushButton *>("oms-output-a")->text() == tr("dock.start"));
    assert(testDock->findChild<QPushButton *>("oms-output-b")->text() == tr("dock.stop"));
    assert(testDock->findChild<QPushButton *>("oms-output-c")->text() == tr("dock.cancel"));
    assert(testDock->findChild<QPushButton *>("oms-output-d")->text() == tr("dock.cancel"));
    assert(testDock->findChild<QPushButton *>("oms-output-f")->text() == tr("dock.start"));

    oms_prompt(50, "RawTarget", "rtmps://raw.example/app", false, false);
    pump();
    auto *dialog = testMain->findChild<QDialog *>("oms-credentials");
    assert(dialog && dialog->windowTitle() == tr("dock.credentials_title"));
    assert(hasText(dialog, tr("dock.stream_key")) && hasText(dialog, QStringLiteral("RawTarget")));
    assert(hasText(dialog, QStringLiteral("rtmps://raw.example/app")));
    assert(dialog->findChild<QCheckBox *>("oms-save")->text() == tr("dock.save_keychain"));
    assert(dialog->findChild<QPushButton *>("oms-accept")->text() == tr("dock.confirm"));
    assert(dialog->findChild<QPushButton *>("oms-cancel")->text() == tr("dock.cancel"));
    dialog->findChild<QPushButton *>("oms-accept")->click();
    pump();
    assert(hasText(dialog, tr("dock.invalid_key")));

    // The session-only option must remain unavailable while a stored key is still bound.
    oms_prompt(53, "SavedTarget", "rtmps://saved.example/app", false, false, true);
    pump();
    dialog = testMain->findChild<QDialog *>("oms-credentials");
    auto *storage = dialog->findChild<QCheckBox *>("oms-save");
    assert(storage->isChecked() && !storage->isEnabled());
    assert(hasText(dialog, tr("dock.forget_before_session")));

    oms_prompt(51, "RawSRT", "srt://raw.example:9000", true, true);
    pump();
    dialog = testMain->findChild<QDialog *>("oms-credentials");
    assert(dialog && hasText(dialog, tr("dock.stream_id")) && hasText(dialog, tr("dock.passphrase")));
    assert(dialog->findChild<QPushButton *>("oms-reveal-oms-password")->text() == tr("dock.reveal"));
    dialog->findChild<QLineEdit *>("oms-password")->setText(QStringLiteral("short"));
    dialog->findChild<QPushButton *>("oms-accept")->click();
    pump();
    assert(hasText(dialog, tr("dock.invalid_srt")));

    oms_confirm_forget(52, "RawTarget", "rtmps://raw.example/app");
    pump();
    dialog = testMain->findChild<QDialog *>("oms-credentials");
    assert(dialog && dialog->windowTitle() == tr("dock.forget_title"));
    assert(hasText(dialog, tr("dock.forget_question")) && hasText(dialog, QStringLiteral("RawTarget")));
    assert(dialog->findChild<QPushButton *>("oms-accept")->text() == tr("dock.forget"));
    assert(dialog->findChild<QPushButton *>("oms-cancel")->text() == tr("dock.cancel"));
    oms_cancel_prompt();
    pump();
}

void testTransitionSafety()
{
    testCallback(OBS_FRONTEND_EVENT_STREAMING_STARTED, nullptr);
    testCallback(OBS_FRONTEND_EVENT_STREAMING_STOPPING, nullptr);
    testCallback(OBS_FRONTEND_EVENT_STREAMING_STOPPED, nullptr);
    testCallback(OBS_FRONTEND_EVENT_PROFILE_CHANGING, nullptr);
    testCallback(OBS_FRONTEND_EVENT_PROFILE_CHANGED, nullptr);
    testCallback(OBS_FRONTEND_EVENT_PROFILE_RENAMED, nullptr);
    testCallback(OBS_FRONTEND_EVENT_SCENE_COLLECTION_CHANGING, nullptr);
    testCallback(OBS_FRONTEND_EVENT_SCENE_COLLECTION_CHANGED, nullptr);
    const std::vector<int> expected{2, 3, 4, 5, 6, 6, 5, 6};
    assert(events.size() >= expected.size());
    assert(std::equal(expected.rbegin(), expected.rend(), events.rbegin()));
    const auto before = events.size();
    testCallback(OBS_FRONTEND_EVENT_SCENE_CHANGED, nullptr);
    assert(events.size() == before);
    for (auto *menu : testMain->findChildren<QAction *>())
        menu->trigger();
    assert(events.size() == before);
    QCoreApplication::processEvents();
    assert(events.size() == before + 2 && events[before] == 8 && events.back() == 9);
    auto *stop = testDock->findChild<QPushButton *>("oms-stop");

    // The sample is synthetic. Replacing the dialog before its queued delivery cancels the old token.
    replies.clear();
    oms_prompt(30, "Output", "rtmps://example.test/live", false, false);
    auto *dialog = testMain->findChild<QDialog *>("oms-credentials");
    assert(dialog && !dialog->isModal());
    dialog->findChild<QLineEdit *>("oms-key")->setText("fixture");
    dialog->findChild<QPushButton *>("oms-accept")->click();
    oms_confirm_forget(31, "Output", "rtmps://example.test/live");
    QCoreApplication::processEvents();
    assert(replies.empty());
    auto *forget = testMain->findChild<QDialog *>("oms-credentials");
    assert(forget && !forget->findChild<QPushButton *>("oms-accept")->isDefault());
    forget->findChild<QPushButton *>("oms-accept")->click();
    stop->click();
    QCoreApplication::processEvents();
    assert(replies.empty());
    assert(!testMain->findChild<QDialog *>("oms-credentials"));

    oms_prompt(32, "Output", "srt://example.test:9000", true, true);
    dialog = testMain->findChild<QDialog *>("oms-credentials");
    auto *pass = dialog->findChild<QLineEdit *>("oms-password");
    auto *reveal = dialog->findChild<QPushButton *>("oms-reveal-oms-password");
    assert(reveal);
    dialog->activateWindow();
    reveal->setFocus();
    QCoreApplication::processEvents();
    // A visible hold must never grant platform text clients access to the underlying value.
    pass->setText("public-placeholder");
    pass->setFocus();
    QCoreApplication::processEvents();
    assert(pass->hasFocus());
    pass->selectAll();
    for (const auto query :
         {Qt::ImSurroundingText, Qt::ImCurrentSelection, Qt::ImTextBeforeCursor, Qt::ImTextAfterCursor})
        assert(QInputMethod::queryFocusObject(query, {}).toString() != pass->text());
    pass->deselect();
    reveal->setFocus();
    QCoreApplication::processEvents();
    const QImage masked = pass->grab().toImage();
    auto inaccessible = [pass] {
        auto *accessible = QAccessible::queryAccessibleInterface(pass);
        assert(accessible && accessible->text(QAccessible::Value) != pass->text());
        assert(pass->inputMethodQuery(Qt::ImSurroundingText).toString() != pass->text());
        QInputMethodQueryEvent query(Qt::ImSurroundingText | Qt::ImTextBeforeCursor);
        QApplication::sendEvent(pass, &query);
        assert(query.value(Qt::ImSurroundingText).toString() != pass->text());
        assert(query.value(Qt::ImTextBeforeCursor).toString() != pass->text());
    };
    QTest::keyPress(reveal, Qt::Key_Space);
    inaccessible();
    assert(pass->echoMode() == QLineEdit::Password);
    assert(pass->grab().toImage() != masked);
    QTest::keyClick(reveal, Qt::Key_Tab);
    QCoreApplication::processEvents();
    assert(pass->echoMode() == QLineEdit::Password && pass->grab().toImage() == masked);
    QTest::keyRelease(reveal, Qt::Key_Space);
    reveal->setFocus();
    QTest::keyPress(reveal, Qt::Key_Space);
    assert(pass->grab().toImage() != masked);
    QEvent deactivate(QEvent::WindowDeactivate);
    QApplication::sendEvent(dialog, &deactivate);
    assert(pass->echoMode() == QLineEdit::Password && pass->grab().toImage() == masked);
    QTest::keyRelease(reveal, Qt::Key_Space);
    inaccessible();
    pass->setText("short");
    dialog->findChild<QPushButton *>("oms-accept")->click();
    QCoreApplication::processEvents();
    assert(replies.empty());
    pass->setText("valid-passphrase");
    dialog->findChild<QPushButton *>("oms-accept")->click();
    QCoreApplication::processEvents();
    assert(replies.size() == 1 && replies[0].key.empty() && replies[0].password == "valid-passphrase");

    // A profile generation change invalidates queued commands without losing the stop control.
    const auto prior = actions.size();
    oms_display(
        R"({"epoch":"21","serial":"4","revision":"7","items":[{"name":"Test","protocol":"RTMPS","row":{"id":"fresh","state":"idle","has_key":false}}]})");
    auto *output = testDock->findChild<QPushButton *>("oms-output-fresh");
    assert(output && output->isEnabled());
    output->click();
    oms_display(
        R"({"epoch":"22","serial":"5","revision":"7","items":[{"name":"Test","protocol":"RTMPS","row":{"id":"fresh","state":"idle","has_key":false}}]})");
    QCoreApplication::processEvents();
    assert(actions.size() == prior);
    assert(stop->isEnabled());
    output->click();
    QCoreApplication::processEvents();
    assert(actions.size() == prior + 1 && actions.back().start);
    oms_display(
        R"({"epoch":"22","serial":"5","revision":"7","items":[{"name":"Test","protocol":"RTMPS","row":{"id":"fresh","state":"starting"}}]})");
    output->click();
    QCoreApplication::processEvents();
    assert(actions.size() == prior + 2 && !actions.back().start);
    QTest::mouseDClick(output, Qt::LeftButton);
    QTest::mouseRelease(output, Qt::LeftButton);
    QCoreApplication::processEvents();
    assert(actions.size() == prior + 2);
}

void testDockVisualLayout(const QString &locale)
{
    auto tr = [](const char *key) { return QString::fromUtf8(oms_tr(key)); };
    auto pump = []() {
        QCoreApplication::processEvents();
        QCoreApplication::processEvents();
    };
    auto assertUnclipped = [](QWidget *w, bool checkTextHeight) {
        assert(w && w->isVisible());
        auto *area = testDock->findChild<QScrollArea *>();
        if (area && area->isAncestorOf(w))
            area->ensureWidgetVisible(w, 0, 0);
        const QRect r(w->mapTo(testDock, QPoint(0, 0)), w->size());
        assert(r.width() > 0 && r.height() > 0 && r.left() >= 0 && r.right() < testDock->width());
        assert(r.top() >= 0 && r.bottom() < testDock->height());
        if (checkTextHeight)
            assert(r.height() >= w->heightForWidth(r.width()));
    };
    auto assertNoHScroll = []() {
        const auto areas = testDock->findChildren<QScrollArea *>();
        assert(!areas.isEmpty());
        for (QScrollArea *area : areas) {
            auto *bar = area->horizontalScrollBar();
            assert(!bar || (!bar->isVisible() && bar->maximum() == 0));
        }
    };

    const QSize savedSize = testDock->size();
    const QFont savedFont = testDock->font();
    testDock->resize(280, 490);
    testDock->show();
    // Synthetic 3-row snapshot (live with kbps, idle, retry) at compact 280x490 dock width.
    oms_display(
        R"({"epoch":"30","serial":"1","revision":"1","notice":"","items":[)"
        R"({"name":"Primary","protocol":"RTMPS","linked":true,"row":{"id":"a","state":"live","detail":"","has_key":true,"pending":false,"kbps":2400,"drops":0}},)"
        R"({"name":"Backup","protocol":"SRT","linked":false,"row":{"id":"b","state":"idle","detail":"","has_key":true,"pending":false,"kbps":0,"drops":0}},)"
        R"({"name":"Relay","protocol":"RTMP","linked":true,"row":{"id":"c","state":"retry","detail":"","has_key":true,"pending":false,"kbps":0,"drops":0}}]})");
    pump();

    assert(testDock->width() == 280 && testDock->height() == 490 && testDock->styleSheet().isEmpty());
    assertNoHScroll();
    auto *settings = testDock->findChild<QPushButton *>("oms-settings");
    auto *stop = testDock->findChild<QPushButton *>("oms-stop");
    auto *summary = testDock->findChild<QLabel *>("oms-summary");
    const std::vector<QPushButton *> expected{settings, testDock->findChild<QPushButton *>("oms-output-a"),
                                              testDock->findChild<QPushButton *>("oms-output-b"),
                                              testDock->findChild<QPushButton *>("oms-output-c"), stop};
    assert(summary && summary->text().contains(tr("dock.estimate").arg(1).arg(3).arg(2.40, 0, 'f', 2)));
    assert(settings && settings->text() == tr("dock.settings") && stop && stop->text() == tr("dock.stop_all"));

    // Styled buttons must keep ids, labels, local Qt icons, 32px min height, and stylesheet-free parents.
    for (QPushButton *btn : expected) {
        assert(btn && btn->isEnabled() && !btn->icon().isNull() && btn->minimumHeight() >= 32);
        assert(!btn->accessibleName().isEmpty());
        for (QWidget *p = btn; p; p = p->parentWidget())
            assert(p->styleSheet().isEmpty());
    }
    struct Row {
        const char *id, *name, *proto, *stateKey, *actKey;
    };
    const Row rows[] = {{"a", "Primary", "RTMPS", "dock.live", "dock.stop"},
                        {"b", "Backup", "SRT", "dock.idle", "dock.start"},
                        {"c", "Relay", "RTMP", "dock.retry", "dock.cancel"}};
    for (const auto &row : rows) {
        const auto id = QLatin1StringView(row.id);
        auto *title = testDock->findChild<QLabel *>(QStringLiteral("oms-title-") + id);
        auto *state = testDock->findChild<QLabel *>(QStringLiteral("oms-state-") + id);
        auto *meta = testDock->findChild<QLabel *>(QStringLiteral("oms-meta-") + id);
        auto *btn = testDock->findChild<QPushButton *>(QStringLiteral("oms-output-") + id);
        assert(title && state && meta && btn && title->font().weight() > meta->font().weight());
        assert(title->text().contains(QLatin1StringView(row.name)) && state->text().contains(tr(row.stateKey)));
        assert(meta->text().contains(QLatin1StringView(row.proto)) && btn->text() == tr(row.actKey));
        assert(btn->accessibleName() == tr("dock.accessible_action").arg(QString::fromUtf8(row.name), tr(row.actKey)));
    }
    // Tab chain must visit only visible enabled buttons in settings->a->b->c->stop order.
    std::vector<QPushButton *> chain{settings};
    QWidget *cur = settings->nextInFocusChain();
    for (int step = 0; cur && cur != settings && step < 512; ++step, cur = cur->nextInFocusChain())
        if (auto *b = qobject_cast<QPushButton *>(cur);
            b && testDock->isAncestorOf(b) && b->isVisible() && b->isEnabled() && (b->focusPolicy() & Qt::TabFocus))
            chain.push_back(b);
    assert(chain == expected);

    // 320x620 with 24px font must stay unclipped with no horizontal scrollbars.
    QFont largeFont = savedFont;
    largeFont.setPixelSize(24);
    testDock->resize(320, 620);
    testDock->setFont(largeFont);
    pump();
    // Reflow can add a vertical scrollbar and queue another layout pass.
    assert(QTest::qWaitFor(
        [] {
            for (auto *readout : testDock->findChildren<QLabel *>())
                if (readout->isVisible() && readout->height() < readout->heightForWidth(readout->width()))
                    return false;
            return true;
        },
        500));
    if (const auto path = qEnvironmentVariable("OBS_MULTISTREAM_DOCK_CAPTURE"); !path.isEmpty())
        assert(testDock->grab().save(QDir(path).filePath(locale + "-large.png")));
    assert(testDock->width() == 320 && testDock->height() == 620);
    assertNoHScroll();
    for (QPushButton *btn : expected)
        assertUnclipped(btn, false);
    assertUnclipped(summary, true);
    // Neither line of the translated emergency label may touch the outside of its border.
    testDock->setFocus(Qt::MouseFocusReason);
    const auto footer = stop->grab().toImage();
    for (const int y : {0, footer.height() - 1})
        for (int x = 0; x < footer.width(); ++x)
            assert(footer.pixelColor(x, y) == footer.pixelColor(0, y));
    for (const auto &row : rows)
        for (const char *prefix : {"oms-title-", "oms-state-", "oms-meta-"})
            assertUnclipped(testDock->findChild<QLabel *>(QString::fromLatin1(prefix) + QLatin1StringView(row.id)),
                            true);
    testDock->activateWindow();
    settings->setFocus(Qt::TabFocusReason);
    pump();
    auto *previous = settings;
    for (auto *control : expected) {
        if (control == settings)
            continue;
        QTest::keyClick(previous, Qt::Key_Tab);
        assert(QTest::qWaitFor(
            [control] { return control->hasFocus() && control->visibleRegion().contains(control->rect().center()); },
            500));
        previous = control;
    }

    const QString longName(96, 'W');
    const auto longRow =
        QStringLiteral(
            R"({"epoch":"31","serial":"2","revision":"1","items":[)"
            R"({"name":"%1","protocol":"RTMPS","linked":true,"row":{"id":"d","state":"failed","has_key":false}}]})")
            .arg(longName)
            .toUtf8();
    testDock->resize(280, 530);
    oms_display(longRow.constData());
    pump();
    auto *name = testDock->findChild<QLabel *>("oms-title-d");
    assert(name && name->text() == longName);
    assert(QTest::qWaitFor([name] { return name->height() >= name->heightForWidth(name->width()); }, 500));
    assertNoHScroll();
    assertUnclipped(stop, false);
    assertUnclipped(testDock->findChild<QPushButton *>("oms-output-d"), false);
    testDock->setFont(savedFont);
    testDock->resize(savedSize);
    pump();

    // A valid but long application path must remain inspectable without losing the cancel action.
    const auto endpoint = QByteArray("rtmps://studio.example.net/") + QByteArray(980, 'W');
    oms_prompt(505, longName.toUtf8().constData(), endpoint.constData(), false, false);
    pump();
    auto *dialog = testMain->findChild<QDialog *>("oms-credentials");
    assert(dialog);
    auto *host = dialog->findChild<QLabel *>("oms-destination");
    auto *cancel = dialog->findChild<QPushButton *>("oms-cancel");
    assert(host && cancel && host->text().contains(QString::fromLatin1(endpoint)));
    assert(dialog->findChild<QCheckBox *>("oms-save")->minimumHeight() >= 32);
    assert(QTest::qWaitFor([host] { return host->height() >= host->heightForWidth(host->width()); }, 500));
    auto *address = dialog->findChild<QScrollArea *>();
    assert(address && address->verticalScrollBar()->maximum() > 0 && !address->horizontalScrollBar()->isVisible());
    assert(dialog->height() < 600 && cancel->isVisible());
    oms_cancel_prompt();
}

// Optional captures use only the synthetic host, public example addresses and empty inputs.
void captureWidgets(const QString &locale)
{
    const auto folder = qEnvironmentVariable("OBS_MULTISTREAM_DOCK_CAPTURE");
    if (folder.isEmpty())
        return;
    assert(QGuiApplication::platformName() == "offscreen" && QDir(folder).exists());
    const auto original = QApplication::palette();
    const auto originalFont = QApplication::font();
    auto font = originalFont;
    font.setFamily(locale == "jp" ? "Noto Sans CJK JP" : "Noto Sans CJK KR");
    font.setPixelSize(14);
    QApplication::setFont(font);
    const auto capture = [&](QWidget *widget, const QString &name) {
        assert(widget);
        QCoreApplication::processEvents();
        QCoreApplication::processEvents();
        const QString path = QDir(folder).filePath(locale + "-" + name + ".png");
        assert(widget->grab().save(path));
    };
    // Reuse the real dock across palette changes so screenshots catch stale per-widget colors.
    for (bool dark : {false, true}) {
        QPalette palette = original;
        const QColor ink(dark ? "#f4f5fa" : "#18212d");
        palette.setColor(QPalette::Window, QColor(dark ? "#1d1f26" : "#f5f7fa"));
        palette.setColor(QPalette::WindowText, ink);
        palette.setColor(QPalette::Text, ink);
        palette.setColor(QPalette::ButtonText, ink);
        palette.setColor(QPalette::Button, QColor(dark ? "#323540" : "#ffffff"));
        palette.setColor(QPalette::Base, QColor(dark ? "#272a33" : "#ffffff"));
        palette.setColor(QPalette::Highlight, QColor(dark ? "#284cb8" : "#0067c0"));
        palette.setColor(QPalette::HighlightedText, Qt::white);
        QApplication::setPalette(palette);
        const QString mode = dark ? "dark" : "light";
        oms_display(
            R"({"epoch":"41","serial":"1","revision":"1","notice":"","items":[)"
            R"({"name":"Studio Live","protocol":"RTMPS","linked":true,"row":{"id":"a","state":"live","has_key":true,"kbps":17128}},)"
            R"({"name":"Channel B","protocol":"RTMP","linked":true,"row":{"id":"b","state":"live","has_key":true,"kbps":8192}},)"
            R"({"name":"Studio Relay","protocol":"SRT","linked":false,"row":{"id":"c","state":"idle","has_key":true}},)"
            R"({"name":"Backup","protocol":"RTMPS","linked":true,"row":{"id":"d","state":"retry","has_key":true}}]})");
        testDock->resize(320, 480);
        testDock->show();
        testDock->setFocus(Qt::MouseFocusReason);
        capture(testDock, mode + "-dock");
        testDock->resize(280, 480);
        capture(testDock, mode + "-narrow");
        auto *list = testDock->findChild<QScrollArea *>();
        assert(list && QTest::qWaitFor([list] { return list->verticalScrollBar()->maximum() == 0; }, 500));
        oms_prompt(501, "Studio Relay", "srt://relay.example.net:9000", true, true);
        auto *dialog = testMain->findChild<QDialog *>("oms-credentials");
        assert(dialog);
        capture(dialog, mode + "-credentials");
        oms_cancel_prompt();
        oms_confirm_forget(502, "Studio Live", "rtmps://studio.example.net/live");
        capture(testMain->findChild<QDialog *>("oms-credentials"), mode + "-forget");
        oms_cancel_prompt();
        if (dark) {
            QPalette high = palette;
            high.setColor(QPalette::Window, Qt::black);
            high.setColor(QPalette::Button, Qt::black);
            high.setColor(QPalette::WindowText, Qt::white);
            high.setColor(QPalette::Highlight, Qt::yellow);
            high.setColor(QPalette::HighlightedText, Qt::black);
            QApplication::setPalette(high);
            testDock->activateWindow();
            testDock->findChild<QPushButton *>("oms-output-c")->setFocus(Qt::TabFocusReason);
            capture(testDock, "high-contrast");
            QApplication::setPalette(palette);
        }
        oms_display(R"({"epoch":"41","serial":"1","revision":"1","items":[]})");
        capture(testDock, mode + "-empty");
    }
    QApplication::setPalette(original);
    QApplication::setFont(originalFont);
}

void runTests(const QString &locale)
{
    auto findVisibleDialog = []() -> QDialog * {
        for (QWidget *topLevel : QApplication::topLevelWidgets()) {
            if (auto *dialog = qobject_cast<QDialog *>(topLevel); dialog && dialog->isVisible())
                return dialog;
        }
        return nullptr;
    };
    auto assertAccessibleAtWidth = [](QWidget *control) {
        assert(control != nullptr && control->isVisible());
        const QRect bounds(control->mapTo(testDock, QPoint(0, 0)), control->size());
        assert(bounds.width() > 0 && bounds.height() > 0);
        assert(bounds.left() >= 0 && bounds.right() < testDock->width());
    };
    auto countEvent = [](int code) { return static_cast<int>(std::count(events.begin(), events.end(), code)); };

    // Initialization must succeed once and avoid reentrant Rust callbacks.
    assert(oms_api_version() == LIBOBS_API_VER);
    assert(oms_init() && !oms_init());
    assert(testDock != nullptr && testCallback != nullptr);
    assert(events.empty() && actions.empty() && replies.empty());

    testCallback(OBS_FRONTEND_EVENT_FINISHED_LOADING, nullptr);
    QCoreApplication::processEvents();
    assert(countEvent(1) == 1);
    for (int step = 0; step < 25 && ticks == 0; ++step)
        QTest::qWait(50);
    assert(ticks > 0);

    // Constrain the dock to the 320px minimum width and verify layout and focus retention.
    testDock->resize(320, 480);
    testDock->show();
    constexpr char idleJson[] =
        R"({"epoch":"4294967297","serial":"2","revision":"3","notice":"Ready","items":)"
        R"([{"name":"Studio","protocol":"RTMPS","linked":true,"row":{"id":"a","state":"idle",)"
        R"("detail":"ready","has_key":true,"pending":false,"kbps":0,"drops":0}}]})";
    oms_display(idleJson);
    assert(actions.empty());
    QCoreApplication::processEvents();

    auto *settingsButton = testDock->findChild<QPushButton *>("oms-settings");
    auto *stopButton = testDock->findChild<QPushButton *>("oms-stop");
    auto *outputButton = testDock->findChild<QPushButton *>("oms-output-a");
    assert(testDock->width() == 320);
    assert(stopButton && stopButton->property("class").toString().contains("text-danger"));
    assertAccessibleAtWidth(settingsButton);
    assertAccessibleAtWidth(stopButton);
    assertAccessibleAtWidth(outputButton);

    testDock->activateWindow();
    outputButton->setFocus();
    QCoreApplication::processEvents();
    assert(QApplication::focusWidget() == outputButton);
    // Updating row state in place must preserve keyboard focus on the same button instance.
    constexpr char liveJson[] =
        R"({"epoch":"4294967297","serial":"2","revision":"4","notice":"Live","items":)"
        R"([{"name":"Studio","protocol":"RTMPS","linked":true,"row":{"id":"a","state":"live",)"
        R"("detail":"ok","has_key":true,"pending":false,"kbps":1200,"drops":0}}]})";
    oms_display(liveJson);
    QCoreApplication::processEvents();
    auto *summary = testDock->findChild<QLabel *>("oms-summary");
    assert(summary && summary->text().contains("1 / 1") && summary->text().contains("1.20"));
    assert(testDock->findChild<QPushButton *>("oms-output-a") == outputButton);
    assert(QApplication::focusWidget() == outputButton);
    const auto originalFont = testDock->font();
    auto largeFont = originalFont;
    largeFont.setPixelSize(24);
    testDock->setFont(largeFont);
    QCoreApplication::processEvents();
    assert(testDock->width() == 320);
    assertAccessibleAtWidth(settingsButton);
    assertAccessibleAtWidth(stopButton);
    assertAccessibleAtWidth(outputButton);
    testDock->setFont(originalFont);

    // User clicks must dispatch asynchronously through the main-thread event queue.
    outputButton->click();
    assert(actions.empty());
    QCoreApplication::processEvents();
    assert(actions.size() == 1 && actions[0].id == "a" && !actions[0].start);
    assert(actions[0].epoch == 4294967297ULL && actions[0].serial == 2ULL && actions[0].revision == 4ULL);

    const size_t eventCountBeforeControls = events.size();
    settingsButton->click();
    stopButton->click();
    assert(events.size() == eventCountBeforeControls);
    QCoreApplication::processEvents();
    assert(events.size() == eventCountBeforeControls + 2);
    assert(events[eventCountBeforeControls] == 8 && events[eventCountBeforeControls + 1] == 9);

    // Stale prompt cancellation must close the dialog without invoking oms_key_reply.
    oms_prompt(101, "Studio", "rtmps://live.example/app", false, false);
    assert(replies.empty());
    QCoreApplication::processEvents();
    QDialog *rtmpDialog = findVisibleDialog();
    assert(rtmpDialog != nullptr && rtmpDialog->objectName() == "oms-credentials");
    auto *rtmpKeyEdit = rtmpDialog->findChild<QLineEdit *>("oms-key");
    auto *rtmpPasswordEdit = rtmpDialog->findChild<QLineEdit *>("oms-password");
    assert(rtmpKeyEdit != nullptr && rtmpKeyEdit->echoMode() == QLineEdit::Password);
    assert(rtmpPasswordEdit == nullptr || !rtmpPasswordEdit->isVisible());
    oms_cancel_prompt();
    oms_cancel_prompt();
    assert(replies.empty());
    QCoreApplication::processEvents();
    assert(findVisibleDialog() == nullptr && replies.empty());

    // Encrypted SRT prompts must mask both secrets and honor opting into session-only mode.
    oms_prompt(202, "SRT Feed", "srt://ingest.example:9000", true, true);
    QCoreApplication::processEvents();
    QDialog *srtDialog = findVisibleDialog();
    assert(srtDialog != nullptr && srtDialog->objectName() == "oms-credentials");
    auto *srtKeyEdit = srtDialog->findChild<QLineEdit *>("oms-key");
    auto *srtPasswordEdit = srtDialog->findChild<QLineEdit *>("oms-password");
    auto *saveCheckBox = srtDialog->findChild<QCheckBox *>("oms-save");
    auto *acceptButton = srtDialog->findChild<QPushButton *>("oms-accept");
    assert(srtKeyEdit != nullptr && srtKeyEdit->echoMode() == QLineEdit::Password);
    assert(srtPasswordEdit != nullptr && srtPasswordEdit->isVisible());
    assert(srtPasswordEdit->echoMode() == QLineEdit::Password);
    assert(saveCheckBox != nullptr && saveCheckBox->isChecked() && acceptButton != nullptr);
    saveCheckBox->setChecked(false);
    srtKeyEdit->setText("stream-id-1");
    srtPasswordEdit->setText("passphrase-1");
    acceptButton->click();
    assert(replies.empty());
    QCoreApplication::processEvents();
    assert(replies.size() == 1 && replies[0].token == 202 && replies[0].mode == 2);
    assert(replies[0].key == "stream-id-1" && replies[0].password == "passphrase-1");

    // Forget confirmation must emit mode 3 with empty credentials once approved.
    oms_confirm_forget(303, "Studio", "rtmps://live.example/app");
    assert(replies.size() == 1);
    QCoreApplication::processEvents();
    QDialog *forgetDialog = findVisibleDialog();
    assert(forgetDialog != nullptr);
    auto *forgetAccept = forgetDialog->findChild<QPushButton *>("oms-accept");
    assert(forgetAccept != nullptr);
    forgetAccept->click();
    assert(replies.size() == 1);
    QCoreApplication::processEvents();
    assert(replies.size() == 2 && replies[1].token == 303 && replies[1].mode == 3);
    assert(replies[1].key.empty() && replies[1].password.empty());

    // Dock controls must not register global shortcuts or hijack keystrokes aimed at OBS.
    for (QPushButton *button : testDock->findChildren<QPushButton *>())
        assert(button->shortcut().isEmpty() && !button->autoDefault() && !button->isDefault());
    for (QShortcut *shortcut : testDock->findChildren<QShortcut *>())
        assert(shortcut->context() == Qt::WidgetShortcut || shortcut->context() == Qt::WidgetWithChildrenShortcut);
    const size_t eventsBeforeKeys = events.size();
    testMain->show();
    testMain->activateWindow();
    testMain->setFocus();
    QTest::keyClick(testMain, Qt::Key_Return);
    QTest::keyClick(testMain, Qt::Key_Space);
    QCoreApplication::processEvents();
    assert(actions.size() == 1 && events.size() == eventsBeforeKeys);

    // Shutdown signals and detach calls must be idempotent and halt further ticks.
    testKeySafety(testDock);
    testLocalizedControls();
    testTransitionSafety();
    captureWidgets(locale);
    testDockVisualLayout(locale);
    const auto openCount = countEvent(8);
    settingsButton->click();
    auto shutdownCallback = testCallback;
    testCallback(OBS_FRONTEND_EVENT_SCRIPTING_SHUTDOWN, nullptr);
    QCoreApplication::processEvents();
    assert(countEvent(7) == 1);
    assert(countEvent(8) == openCount);
    shutdownCallback(OBS_FRONTEND_EVENT_EXIT, nullptr);
    oms_detach();
    oms_detach();
    QCoreApplication::processEvents();
    assert(countEvent(7) == 1);
    const int ticksAfterShutdown = ticks;
    QTest::qWait(150);
    assert(ticks == ticksAfterShutdown);
}

int main(int argc, char **argv)
{
    assert(argc == 2);
    loadCatalog(argv[1]);
    QApplication app(argc, argv);
    QWidget main;
    testMain = &main;
    assert(!oms_init() && !testDock && !testCallback);
    allowRegistration = true;
    const QString path = QString::fromUtf8(argv[1]);
    runTests(path.contains("/jp/") ? "jp" : path.contains("/ko/") ? "ko" : "en");
    assert(!testDock && !testCallback);
    assert(main.findChildren<QAction *>().isEmpty());
    assert(main.findChildren<QDialog *>().isEmpty());
    return 0;
}
