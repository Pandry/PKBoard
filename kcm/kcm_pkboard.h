/**
 * SPDX-FileCopyrightText: 2026 GraphicHealer
 *
 * SPDX-License-Identifier: MIT
 */
#pragma once

#include <KQuickConfigModule>
#include <QMap>
#include <QVariantMap>

class QProcess;

// The System Settings page for PKBoard. It edits the same plain
// "key = value" config file the keyboard reads (~/.config/pkboard/config)
// and tells the running keyboard to reload it on save.
class PKBoardModule : public KQuickConfigModule
{
    Q_OBJECT
    Q_PROPERTY(QVariantMap settings READ settings NOTIFY settingsChanged)
    Q_PROPERTY(bool running READ running NOTIFY runningChanged)
    Q_PROPERTY(QString version READ version CONSTANT)
    Q_PROPERTY(bool inputMethod READ inputMethod CONSTANT)
    Q_PROPERTY(QString configPath READ configPath CONSTANT)
    // Whether vibration can work here: a force-feedback device or feedbackd.
    Q_PROPERTY(bool vibrateAvailable READ vibrateAvailable CONSTANT)
    // Whether a click can play: pw-play/paplay/aplay on PATH.
    Q_PROPERTY(bool soundAvailable READ soundAvailable CONSTANT)
    // Whether this machine can be in tablet mode (KWin).
    Q_PROPERTY(bool tabletModeAvailable READ tabletModeAvailable CONSTANT)
    // Whether a touchscreen or digitizer is present (udev).
    Q_PROPERTY(bool touchAvailable READ touchAvailable CONSTANT)
    // Login-screen state: "enabled", "disabled",
    // "needs-system-install", "unsupported" (no Plasma Login Manager).
    Q_PROPERTY(QString loginScreen READ loginScreen NOTIFY loginScreenChanged)
    // Every theme, as [{value, text}]: the keyboard's own list, with the
    // user's theme files.
    Q_PROPERTY(QVariantList themes READ themes NOTIFY themesChanged)
    // The list could not be read, or the folder not opened, the last time.
    Q_PROPERTY(bool themesFailed READ themesFailed NOTIFY themesFailedChanged)
    Q_PROPERTY(bool themesFolderFailed READ themesFolderFailed NOTIFY themesFolderFailedChanged)
    // What can recognise speech, as [{value, text}], and how much room the
    // files for it take.
    Q_PROPERTY(QVariantList voiceEngines READ voiceEngines CONSTANT)
    Q_PROPERTY(int voiceFilesMegabytes READ voiceFilesMegabytes NOTIFY voiceFilesChanged)
    // They could not be deleted the last time.
    Q_PROPERTY(bool voiceFilesFailed READ voiceFilesFailed NOTIFY voiceFilesFailedChanged)
    // NebulaKeys' settings are still to be moved here. A config written now
    // would keep them out for good.
    Q_PROPERTY(bool oldSettingsWait READ oldSettingsWait NOTIFY settingsChanged)

public:
    PKBoardModule(QObject *parent, const KPluginMetaData &data);

    QVariantMap settings() const;
    bool running() const;
    QString version() const;
    // Whether KWin's virtual keyboard slot points at us.
    bool inputMethod() const;
    QString configPath() const;
    bool vibrateAvailable() const;
    bool soundAvailable() const;
    bool tabletModeAvailable() const;
    bool touchAvailable() const;
    QString loginScreen() const;
    QVariantList themes() const;
    bool themesFailed() const;
    bool themesFolderFailed() const;
    QVariantList voiceEngines() const;
    int voiceFilesMegabytes() const;
    bool voiceFilesFailed() const;
    bool oldSettingsWait() const;

    // Installed apps for the media-key editor's "app" type:
    // [{id, name, icon}] from the XDG applications dirs.
    Q_INVOKABLE QVariantList appList() const;
    // Stage a setting; it reaches the file on save().
    Q_INVOKABLE void set(const QString &key, const QVariant &value);
    // Clear the learned words and pairs.
    Q_INVOKABLE void forgetLearned();
    Q_INVOKABLE void deletePractice();
    // See how much room they take now: a download may be going on. The answer
    // comes later.
    Q_INVOKABLE void refreshVoiceFiles();
    // Delete them and switch voice typing off, at once: it isn't one of the
    // settings that wait for save().
    Q_INVOKABLE void deleteVoiceFiles();
    // --show / --hide / --quit the running keyboard.
    Q_INVOKABLE void sendCommand(const QString &command);
    // Read the themes again: a file may have come or gone. The answer comes
    // later, so a keyboard that hangs doesn't freeze the page.
    Q_INVOKABLE void refreshThemes();
    // Open the folder for the user's themes, made if need be.
    Q_INVOKABLE void openThemesFolder();
    // Switch the login-screen keyboard via the pkexec helper.
    Q_INVOKABLE void setLoginScreen(bool on);

    void load() override;
    void save() override;
    void defaults() override;

Q_SIGNALS:
    void settingsChanged();
    void runningChanged();
    void loginScreenChanged();
    void themesChanged();
    void themesFailedChanged();
    void themesFolderFailedChanged();
    void voiceFilesChanged();
    void voiceFilesFailedChanged();

private:
    void forget(const QString &command, const QStringList &patterns);
    // Every key in the config file, including ones this page doesn't set.
    QMap<QString, QString> readConfig() const;
    // Take the keyboard's answer to `--themes`; empty if there was none.
    void takeThemes(const QString &answer);

    QVariantMap m_settings;
    QVariantList m_themes;
    bool m_themesFailed = false;
    bool m_themesFolderFailed = false;
    // Asking the keyboard for its themes; null when not.
    QProcess *m_themesProbe = nullptr;
    int m_voiceFilesMegabytes = 0;
    bool m_voiceFilesFailed = false;
    // The same for the size of the files for voice typing.
    QProcess *m_voiceFilesProbe = nullptr;
    QString m_version;
};
