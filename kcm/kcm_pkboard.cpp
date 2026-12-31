/**
 * SPDX-FileCopyrightText: 2026 GraphicHealer
 *
 * SPDX-License-Identifier: MIT
 */
#include "kcm_pkboard.h"

#include <KConfigGroup>
#include <KPluginFactory>
#include <KLocalizedString>
#include <KSharedConfig>

#include <QDBusInterface>
#include <QDesktopServices>
#include <QDir>
#include <QFile>
#include <QProcess>
#include <QFileInfo>
#include <QMap>
#include <QSaveFile>
#include <QSet>
#include <QStandardPaths>
#include <QTimer>
#include <QUrl>

#include <cmath>
#include <sys/stat.h>
#include <sys/sysmacros.h>

K_PLUGIN_CLASS_WITH_JSON(PKBoardModule, "kcm_pkboard.json")

namespace
{
QString xdgConfig()
{
    const QString base = qEnvironmentVariable("XDG_CONFIG_HOME");
    return base.startsWith(QLatin1Char('/')) ? base : QDir::homePath() + QStringLiteral("/.config");
}

// The same defaults the keyboard itself uses.
QVariantMap defaultSettings()
{
    return {
        {QStringLiteral("theme"), QStringLiteral("dark")},
        {QStringLiteral("accent"), QStringLiteral("theme")},
        {QStringLiteral("opacity"), 0.88},
        {QStringLiteral("suggestions"), true},
        {QStringLiteral("learning"), true},
        {QStringLiteral("hide_password_keys"), true},
        {QStringLiteral("function_row"), false},
        {QStringLiteral("function_row_mode"), QStringLiteral("media")},
        {QStringLiteral("function_row_keys"),
         QStringLiteral("brightnessdown brightnessup kbdillumtoggle previoussong playpause nextsong "
                        "mute volumedown volumeup sysrq insert delete rfkill sleep search")},
        {QStringLiteral("adaptive_layouts"), true},
        {QStringLiteral("split"), false},
        {QStringLiteral("mode"), QStringLiteral("floating")},
        {QStringLiteral("dock_layout"), QStringLiteral("centered")},
        {QStringLiteral("auto_show"), true},
        {QStringLiteral("auto_show_tablet_only"), false},
        {QStringLiteral("modifier_tap"), QStringLiteral("toggle")},
        {QStringLiteral("tap_modifiers"), QStringLiteral("shift ctrl alt")},
        {QStringLiteral("caps_double_tap_ms"), 300},
        {QStringLiteral("swipe_deadzone"), 12},
        {QStringLiteral("backspace_swipe_distance"), 48},
        {QStringLiteral("spacebar_accel"), true},
        {QStringLiteral("spacebar_accel_level"), 3},
        {QStringLiteral("hold_alternates"), false},
        {QStringLiteral("symbol_hints"), false},
        {QStringLiteral("symbols_enabled"), true},
        {QStringLiteral("key_preview"), true},
        {QStringLiteral("arrow_hold_nav"), false},
        {QStringLiteral("symbols_preset"), QStringLiteral("default")},
        {QStringLiteral("auto_caps"), true},
        {QStringLiteral("double_space_period"), true},
        {QStringLiteral("punct_hold"), true},
        {QStringLiteral("altcodes"), true},
        {QStringLiteral("spacebar_cursor"), true},
        {QStringLiteral("key_repeat_delay"), 400},
        {QStringLiteral("key_repeat_interval"), 100},
        {QStringLiteral("swipe_typing"), false},
        {QStringLiteral("pen_typing"), true},
        {QStringLiteral("handwriting"), false},
        {QStringLiteral("handwriting_pause_ms"), 900},
        {QStringLiteral("handwriting_learned"), true},
        {QStringLiteral("voice"), false},
        {QStringLiteral("voice_engine"), QStringLiteral("tinyasr")},
        {QStringLiteral("voice_silence_s"), 10},
        {QStringLiteral("backspace_swipe"), true},
        {QStringLiteral("key_sound"), false},
        {QStringLiteral("key_sound_volume"), 50},
        {QStringLiteral("key_vibrate"), false},
        {QStringLiteral("key_vibrate_ms"), 20},
    };
}

// PKBoard installs where install.sh put it; find it there or on PATH.
QString binPath()
{
    const QString local = QDir::homePath() + QStringLiteral("/.local/bin/pkboard");
    for (const QString &path : {local,
                                QStringLiteral("/usr/local/bin/pkboard"),
                                QStringLiteral("/usr/bin/pkboard")}) {
        if (QFile::exists(path)) {
            return path;
        }
    }
    const QString onPath = QStandardPaths::findExecutable(QStringLiteral("pkboard"));
    return onPath.isEmpty() ? QStringLiteral("pkboard") : onPath;
}

// What the keyboard program prints for `option`; empty if it fails.
QString askKeyboard(const QString &option)
{
    QProcess process;
    process.start(binPath(), {option});
    if (!process.waitForFinished(3000) || process.exitStatus() != QProcess::NormalExit || process.exitCode() != 0) {
        return QString();
    }
    return QString::fromUtf8(process.readAllStandardOutput());
}

// A bit in a sysfs capability bitmap: the file prints 64-bit words most-
// significant first, so bit N is bit N%64 of the N/64-th word from the end.
bool hasBit(const QByteArray &bitmap, int bit)
{
    const QByteArrayList words = bitmap.trimmed().split(' ');
    const int word = bit / 64;
    if (words.size() <= word) {
        return false;
    }
    bool ok = false;
    const qulonglong bits = words.at(words.size() - 1 - word).toULongLong(&ok, 16);
    return ok && (bits & (1ULL << (bit % 64)));
}

// The same probe the keyboard makes, via sysfs so no device permissions
// are needed: FF_RUMBLE (0x50) in any event node's ff bitmap.
bool hasForceFeedback()
{
    const QDir input(QStringLiteral("/sys/class/input"));
    const QStringList events = input.entryList(QStringList() << QStringLiteral("event*"), QDir::Dirs);
    for (const QString &event : events) {
        QFile file(input.filePath(event + QStringLiteral("/device/capabilities/ff")));
        if (file.open(QIODevice::ReadOnly) && hasBit(file.readAll(), 0x50)) {
            return true;
        }
    }
    return false;
}

// feedbackd registers org.sigxcpu.Feedback; its service file existing
// means D-Bus can activate it, running or not.
bool hasFeedbackd()
{
    for (const QString &dir : QStandardPaths::standardLocations(QStandardPaths::GenericDataLocation)) {
        if (QFile::exists(dir + QStringLiteral("/dbus-1/services/org.sigxcpu.Feedback.service"))) {
            return true;
        }
    }
    return false;
}

// A touchscreen or digitizer pen device. udev tags them
// (ID_INPUT_TOUCHSCREEN / ID_INPUT_TABLET) better than evdev bits can —
// a touchpad advertises BTN_TOUCH too — so read udev's data files by the
// event node's device numbers.
bool hasTouchInput()
{
    const QDir dev(QStringLiteral("/dev/input"));
    const QStringList events = dev.entryList(QStringList() << QStringLiteral("event*"), QDir::Files);
    for (const QString &event : events) {
        struct stat st;
        if (::stat(dev.filePath(event).toLocal8Bit().constData(), &st) != 0 || !S_ISCHR(st.st_mode)) {
            continue;
        }
        QFile data(QStringLiteral("/run/udev/data/c%1:%2").arg(major(st.st_rdev)).arg(minor(st.st_rdev)));
        if (!data.open(QIODevice::ReadOnly)) {
            continue;
        }
        const QByteArray udev = data.readAll();
        if (udev.contains("ID_INPUT_TOUCHSCREEN=1") || udev.contains("ID_INPUT_TABLET=1")) {
            return true;
        }
    }
    return false;
}

// A device with a tablet-mode switch (SW_TABLET_MODE, bit 1 in the sw
// bitmap) — e.g. the Surface DTX. KWin's tabletModeAvailable property
// misses these: its manager only sets it when a switch hotplugs after
// KWin starts, so check the devices ourselves.
bool hasTabletModeSwitch()
{
    const QDir input(QStringLiteral("/sys/class/input"));
    const QStringList events = input.entryList(QStringList() << QStringLiteral("event*"), QDir::Dirs);
    for (const QString &event : events) {
        QFile file(input.filePath(event + QStringLiteral("/device/capabilities/sw")));
        if (file.open(QIODevice::ReadOnly) && hasBit(file.readAll(), 1)) {
            return true;
        }
    }
    return false;
}
}

PKBoardModule::PKBoardModule(QObject *parent, const KPluginMetaData &data)
    : KQuickConfigModule(parent, data)
{
    setButtons(Apply | Default);

    // Settings from when this was NebulaKeys, if the keyboard hasn't been
    // started since: move them before they are read, and before Apply writes.
    askKeyboard(QStringLiteral("--move-old-data"));

    QProcess probe;
    probe.start(binPath(), {QStringLiteral("--version")});
    if (probe.waitForFinished(3000)) {
        // "pkboard 0.5.8"
        m_version = QString::fromUtf8(probe.readAllStandardOutput()).trimmed().section(QLatin1Char(' '), -1);
    }
    if (m_version.isEmpty()) {
        m_version = i18n("not installed");
    }

    load();
}

QString PKBoardModule::configPath() const
{
    return xdgConfig() + QStringLiteral("/pkboard/config");
}

bool PKBoardModule::oldSettingsWait() const
{
    return !QFile::exists(configPath()) && QFile::exists(xdgConfig() + QStringLiteral("/nebulakeys/config"));
}

bool PKBoardModule::vibrateAvailable() const
{
    return hasForceFeedback() || hasFeedbackd();
}

bool PKBoardModule::soundAvailable() const
{
    for (const QString &name : {QStringLiteral("pw-play"), QStringLiteral("paplay"), QStringLiteral("aplay")}) {
        if (!QStandardPaths::findExecutable(name).isEmpty()) {
            return true;
        }
    }
    return false;
}

bool PKBoardModule::tabletModeAvailable() const
{
    // A real switch device answers it, and so does KWin's property — which
    // also covers the no-switch case (touchscreen present, no pointer).
    if (hasTabletModeSwitch()) {
        return true;
    }
    const QDBusInterface kwin(QStringLiteral("org.kde.KWin"),
                              QStringLiteral("/org/kde/KWin"),
                              QStringLiteral("org.kde.KWin.TabletModeManager"),
                              QDBusConnection::sessionBus());
    return kwin.isValid() && kwin.property("tabletModeAvailable").toBool();
}

bool PKBoardModule::touchAvailable() const
{
    return hasTouchInput();
}

QString PKBoardModule::version() const
{
    return m_version;
}

QVariantMap PKBoardModule::settings() const
{
    return m_settings;
}

bool PKBoardModule::running() const
{
    const QString socket = QStandardPaths::writableLocation(QStandardPaths::RuntimeLocation) + QStringLiteral("/pkboard.sock");
    return QFile::exists(socket);
}

bool PKBoardModule::inputMethod() const
{
    const auto wayland = KSharedConfig::openConfig(QStringLiteral("kwinrc"))->group(QStringLiteral("Wayland"));
    return wayland.readEntry(QStringLiteral("InputMethod"), QString()).endsWith(QStringLiteral("/pkboard.desktop"));
}

QMap<QString, QString> PKBoardModule::readConfig() const
{
    QMap<QString, QString> values;
    QFile file(configPath());
    if (file.open(QIODevice::ReadOnly | QIODevice::Text)) {
        while (!file.atEnd()) {
            const QString line = QString::fromUtf8(file.readLine()).trimmed();
            const int eq = line.indexOf(QLatin1Char('='));
            if (line.startsWith(QLatin1Char('#')) || eq <= 0) {
                continue;
            }
            QString key = line.left(eq).trimmed();
            // Renamed keys still read their old name.
            if (key == QLatin1String("hold_for_symbols")) {
                key = QStringLiteral("hold_alternates");
            }
            values[key] = line.mid(eq + 1).trimmed();
        }
    }
    return values;
}

void PKBoardModule::load()
{
    refreshThemes();
    refreshVoiceFiles();
    m_settings = defaultSettings();

    const QMap<QString, QString> saved = readConfig();
    for (auto it = saved.cbegin(); it != saved.cend(); ++it) {
        const QString &key = it.key();
        const QString &value = it.value();
        if (!m_settings.contains(key)) {
            continue;
        }
        // No name means dark, as the keyboard reads it (src/config.rs).
        if (key == QLatin1String("theme") && value.isEmpty()) {
            continue;
        }
        if (m_settings[key].typeId() == QMetaType::Bool) {
            m_settings[key] = (value == QStringLiteral("true"));
        } else if (m_settings[key].typeId() == QMetaType::Double) {
            m_settings[key] = value.toDouble();
        } else if (m_settings[key].typeId() == QMetaType::Int) {
            m_settings[key] = value.toInt();
        } else {
            m_settings[key] = value;
        }
    }
    Q_EMIT settingsChanged();
}

void PKBoardModule::save()
{
    if (oldSettingsWait()) {
        // The page shows the defaults: try the move again, and show what
        // comes of it instead of saving them.
        askKeyboard(QStringLiteral("--move-old-data"));
        load();
        return;
    }
    QDir().mkpath(QFileInfo(configPath()).absolutePath());
    // What this page doesn't show (position, size, whether it was open) is
    // the keyboard's: keep what it saved last, not what was there when the
    // page opened.
    const QMap<QString, QString> saved = readConfig();
    QSaveFile file(configPath());
    if (!file.open(QIODevice::WriteOnly | QIODevice::Text)) {
        return;
    }
    for (auto it = saved.cbegin(); it != saved.cend(); ++it) {
        if (!m_settings.contains(it.key())) {
            file.write(it.key().toUtf8() + " = " + it.value().toUtf8() + "\n");
        }
    }
    for (auto it = m_settings.cbegin(); it != m_settings.cend(); ++it) {
        const QVariant value = it.value();
        file.write(it.key().toUtf8() + " = " +
                   (value.typeId() == QMetaType::Bool ? (value.toBool() ? "true" : "false") : value.toString().toUtf8()) + "\n");
    }
    if (!file.commit()) {
        return;
    }
    sendCommand(QStringLiteral("--reload"));
}

void PKBoardModule::defaults()
{
    m_settings = defaultSettings();
    setNeedsSave(true);
    Q_EMIT settingsChanged();
}

void PKBoardModule::set(const QString &key, const QVariant &value)
{
    if (!m_settings.contains(key) || m_settings[key] == value) {
        return;
    }
    m_settings[key] = value;
    setNeedsSave(true);
    Q_EMIT settingsChanged();
}

QVariantList PKBoardModule::appList() const
{
    // .desktop files under every XDG applications dir, first dir winning
    // on a duplicate id — the same precedence menus use.
    QVariantList out;
    QSet<QString> seen;
    for (const QString &dir : QStandardPaths::standardLocations(QStandardPaths::ApplicationsLocation)) {
        const QDir d(dir);
        for (const QFileInfo &file : d.entryInfoList({QStringLiteral("*.desktop")}, QDir::Files, QDir::Name)) {
            const QString id = file.completeBaseName();
            if (seen.contains(id)) {
                continue;
            }
            QFile f(file.absoluteFilePath());
            if (!f.open(QIODevice::ReadOnly | QIODevice::Text)) {
                continue;
            }
            QString name, icon;
            bool skip = false;
            bool inEntry = false;
            while (!f.atEnd()) {
                const QString line = QString::fromUtf8(f.readLine()).trimmed();
                if (line.startsWith(QLatin1Char('['))) {
                    inEntry = line == QLatin1String("[Desktop Entry]");
                    continue;
                }
                if (!inEntry) {
                    continue;
                }
                if (line.startsWith(QLatin1String("Name="))) {
                    name = line.mid(5);
                } else if (line.startsWith(QLatin1String("Icon="))) {
                    icon = line.mid(5);
                } else if (line == QLatin1String("NoDisplay=true") || line == QLatin1String("Hidden=true")) {
                    skip = true;
                    break;
                }
            }
            if (!skip && !name.isEmpty()) {
                seen.insert(id);
                out.append(QVariantMap{{QStringLiteral("id"), id}, {QStringLiteral("name"), name}, {QStringLiteral("icon"), icon}});
            }
        }
    }
    return out;
}

QVariantList PKBoardModule::themes() const
{
    return m_themes;
}

bool PKBoardModule::themesFailed() const
{
    return m_themesFailed;
}

bool PKBoardModule::themesFolderFailed() const
{
    return m_themesFolderFailed;
}

void PKBoardModule::refreshThemes()
{
    if (m_themesProbe) {
        return;
    }
    m_themesProbe = new QProcess(this);
    connect(m_themesProbe, &QProcess::finished, this, [this](int code, QProcess::ExitStatus status) {
        const bool good = status == QProcess::NormalExit && code == 0;
        takeThemes(good ? QString::fromUtf8(m_themesProbe->readAllStandardOutput()) : QString());
    });
    // A program that doesn't start doesn't finish either.
    connect(m_themesProbe, &QProcess::errorOccurred, this, [this](QProcess::ProcessError error) {
        if (error == QProcess::FailedToStart) {
            takeThemes(QString());
        }
    });
    QTimer::singleShot(3000, m_themesProbe, &QProcess::kill);
    m_themesProbe->start(binPath(), {QStringLiteral("--themes")});
}

void PKBoardModule::takeThemes(const QString &answer)
{
    m_themesProbe->deleteLater();
    m_themesProbe = nullptr;

    QVariantList themes;
    // One per line: the name in the config, a tab, the name to show.
    const QStringList lines = answer.split(QLatin1Char('\n'), Qt::SkipEmptyParts);
    for (const QString &line : lines) {
        if (line.contains(QLatin1Char('\t'))) {
            themes.append(QVariantMap{{QStringLiteral("value"), line.section(QLatin1Char('\t'), 0, 0)},
                                      {QStringLiteral("text"), line.section(QLatin1Char('\t'), 1)}});
        }
    }
    // There are always the built-in ones. Without them, keep the last list.
    const bool failed = themes.isEmpty();
    if (!failed && themes != m_themes) {
        m_themes = themes;
        Q_EMIT themesChanged();
    }
    if (failed != m_themesFailed) {
        m_themesFailed = failed;
        Q_EMIT themesFailedChanged();
    }
}

QVariantList PKBoardModule::voiceEngines() const
{
    QVariantList engines;
    const QStringList lines = askKeyboard(QStringLiteral("--voice-engines")).split(QLatin1Char('\n'), Qt::SkipEmptyParts);
    for (const QString &line : lines) {
        engines.append(QVariantMap{{QStringLiteral("value"), line.section(QLatin1Char('\t'), 0, 0)},
                                   {QStringLiteral("text"), line.section(QLatin1Char('\t'), 1)}});
    }
    return engines;
}

int PKBoardModule::voiceFilesMegabytes() const
{
    return m_voiceFilesMegabytes;
}

bool PKBoardModule::voiceFilesFailed() const
{
    return m_voiceFilesFailed;
}

void PKBoardModule::refreshVoiceFiles()
{
    if (m_voiceFilesProbe) {
        return;
    }
    auto *probe = m_voiceFilesProbe = new QProcess(this);
    const auto done = [this, probe] {
        m_voiceFilesProbe = nullptr;
        probe->deleteLater();
    };
    connect(probe, &QProcess::finished, this, [this, probe, done](int code, QProcess::ExitStatus status) {
        bool good = false;
        const double bytes = QString::fromUtf8(probe->readAllStandardOutput()).trimmed().toDouble(&good);
        done();
        const int megabytes = static_cast<int>(std::ceil(bytes / 1000000));
        if (good && status == QProcess::NormalExit && code == 0 && megabytes != m_voiceFilesMegabytes) {
            m_voiceFilesMegabytes = megabytes;
            Q_EMIT voiceFilesChanged();
        }
    });
    // A program that doesn't start doesn't finish either.
    connect(probe, &QProcess::errorOccurred, this, [done](QProcess::ProcessError error) {
        if (error == QProcess::FailedToStart) {
            done();
        }
    });
    QTimer::singleShot(3000, probe, &QProcess::kill);
    probe->start(binPath(), {QStringLiteral("--voice-files")});
}

void PKBoardModule::deleteVoiceFiles()
{
    // It says so if it worked.
    const bool failed = askKeyboard(QStringLiteral("--delete-voice-files")).isEmpty();
    if (failed != m_voiceFilesFailed) {
        m_voiceFilesFailed = failed;
        Q_EMIT voiceFilesFailedChanged();
    }
    // It switched voice typing off in the file.
    const bool on = readConfig().value(QStringLiteral("voice")) == QLatin1String("true");
    if (!on && m_settings[QStringLiteral("voice")].toBool()) {
        m_settings[QStringLiteral("voice")] = false;
        Q_EMIT settingsChanged();
    }
    refreshVoiceFiles();
}

void PKBoardModule::openThemesFolder()
{
    QString folder = askKeyboard(QStringLiteral("--themes-folder"));
    // Only the line end: a folder's name may end in a space.
    folder.chop(folder.endsWith(QLatin1Char('\n')) ? 1 : 0);
    const bool failed = folder.isEmpty() || !QDesktopServices::openUrl(QUrl::fromLocalFile(folder));
    if (failed != m_themesFolderFailed) {
        m_themesFolderFailed = failed;
        Q_EMIT themesFolderFailedChanged();
    }
    if (!failed) {
        refreshThemes();
    }
}

QString PKBoardModule::loginScreen() const
{
    QProcess probe;
    probe.start(binPath(), {QStringLiteral("--login-screen-status")});
    if (probe.waitForFinished(3000)) {
        const QString out = QString::fromUtf8(probe.readAllStandardOutput()).trimmed();
        if (!out.isEmpty()) {
            return out;
        }
    }
    return QStringLiteral("unsupported");
}

void PKBoardModule::setLoginScreen(bool on)
{
    static const QString helper = [] {
        for (const QString &path : {QStringLiteral("/usr/libexec/pkboard-login-screen"),
                                    QStringLiteral("/usr/local/libexec/pkboard-login-screen")}) {
            if (QFile::exists(path)) {
                return path;
            }
        }
        return QString();
    }();
    if (helper.isEmpty()) {
        return;
    }
    auto *process = new QProcess(this);
    connect(process,
            qOverload<int, QProcess::ExitStatus>(&QProcess::finished),
            process,
            [this, process](int, QProcess::ExitStatus) {
                Q_EMIT loginScreenChanged();
                process->deleteLater();
            });
    process->start(QStringLiteral("pkexec"), {helper, on ? QStringLiteral("on") : QStringLiteral("off")});
}

void PKBoardModule::sendCommand(const QString &command)
{
    const QString bin = binPath();
    if (QFile::exists(bin)) {
        QProcess::startDetached(bin, {command});
    }
}

void PKBoardModule::forgetLearned()
{
    // Every language's: learned.txt, learned.it.txt, learned_next.txt...
    forget(QStringLiteral("--forget"), {QStringLiteral("learned.*txt"), QStringLiteral("learned_next.*txt"), QStringLiteral("learned_phrases.*txt"), QStringLiteral("learned_swipes.*txt"), QStringLiteral("learned_writing.*txt")});
}

void PKBoardModule::deletePractice()
{
    forget(QStringLiteral("--delete-practice"), {QStringLiteral("handwriting-practice.*"), QStringLiteral("handwriting-learned.*")});
}

void PKBoardModule::forget(const QString &command, const QStringList &patterns)
{
    // It asks a running keyboard, or clears the files itself. The socket
    // can outlive the keyboard, so running() can't decide this.
    if (QFile::exists(binPath())) {
        sendCommand(command);
        return;
    }
    const QString base = qEnvironmentVariable("XDG_DATA_HOME").startsWith(QLatin1Char('/'))
        ? qEnvironmentVariable("XDG_DATA_HOME")
        : QDir::homePath() + QStringLiteral("/.local/share");
    QDir dir(base + QStringLiteral("/pkboard"));
    const QStringList files = dir.entryList(patterns, QDir::Files | QDir::Hidden);
    for (const QString &file : files) {
        dir.remove(file);
    }
}

#include "kcm_pkboard.moc"
