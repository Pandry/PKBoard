/**
 * SPDX-FileCopyrightText: 2026 GraphicHealer
 *
 * SPDX-License-Identifier: MIT
 */

import QtQuick
import QtQuick.Layouts

import org.kde.kirigamiaddons.formcard as FormCard

ColumnLayout {
    spacing: 0

    FormCard.FormHeader {
        title: i18n("Layout")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormComboBoxDelegate {
            text: i18n("Mode:")
            model: [i18n("Floating window"), i18n("Floating split"), i18n("Docked at the bottom"), i18n("Docked split")]
            currentIndex: kcm.settings.mode === "docked" ? (kcm.settings.split === true ? 3 : 2) : (kcm.settings.split === true ? 1 : 0)
            onActivated: {
                kcm.set("mode", currentIndex >= 2 ? "docked" : "floating")
                kcm.set("split", currentIndex === 1 || currentIndex === 3)
            }
        }
        FormCard.FormComboBoxDelegate {
            text: i18n("Dock layout:")
            visible: kcm.settings.mode === "docked" && kcm.settings.split !== true
            model: [i18n("Centered key area"), i18n("Stretched across the screen")]
            property list<string> values: ["centered", "full"]
            currentIndex: Math.max(0, values.indexOf(kcm.settings.dock_layout))
            onActivated: kcm.set("dock_layout", values[currentIndex])
        }
        FormCard.FormComboBoxDelegate {
            text: i18n("Theme:")
            // The names are those of BUILT_IN in src/theme.rs.
            readonly property var themes: [
                { value: "dark", text: i18n("Dark") },
                { value: "light", text: i18n("Light") },
                { value: "black", text: i18n("Black (OLED)") },
                { value: "high-contrast", text: i18n("High contrast") },
                { value: "sand", text: i18n("Sand") },
                { value: "rose", text: i18n("Rose") },
                { value: "forest", text: i18n("Forest") },
                { value: "dusk", text: i18n("Dusk") },
                { value: "system-colors", text: i18n("Match system theme") }
            ]
            model: themes.map(theme => theme.text)
            // As the keyboard reads it (ThemeChoice in src/config.rs): "system"
            // is an old name, and one it doesn't know means the default, dark.
            readonly property string current: kcm.settings.theme === "system" ? "system-colors" : kcm.settings.theme
            currentIndex: Math.max(0, themes.findIndex(theme => theme.value === current))
            onActivated: kcm.set("theme", themes[currentIndex].value)
        }
        FormCard.FormComboBoxDelegate {
            id: accentChoice
            // The chosen color, or "" for the theme's own: like the keyboard,
            // which takes only #rrggbb (parse_accent in src/config.rs).
            readonly property string custom: /^#[0-9a-f]{6}$/i.test(kcm.settings.accent) ? kcm.settings.accent : ""
            text: i18n("Accent color:")
            model: [i18n("The theme's own"), i18n("Custom")]
            currentIndex: custom !== "" ? 1 : 0
            onActivated: kcm.set("accent", currentIndex === 1 ? "#3d7bd9" : "theme")
        }
        AccentPicker {
            visible: accentChoice.custom !== ""
            accent: accentChoice.custom
        }
        FormCard.FormSliderDelegate {
            label: i18n("Opacity:")
            from: 0.3
            to: 1.0
            value: kcm.settings.opacity ?? 0.88
            valueText: Math.round(value * 100) + "%"
            onMoved: kcm.set("opacity", Math.round(value * 100) / 100)
        }
    }

    FormCard.FormHeader {
        title: i18n("Behavior")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormCheckDelegate {
            text: i18n("Adapt the layout to the field (numpad, email, URL)")
            checked: kcm.settings.adaptive_layouts === true
            onToggled: kcm.set("adaptive_layouts", checked)
        }
        FormCard.FormCheckDelegate {
            text: i18n("Show the keyboard when a text field is touched")
            checked: kcm.settings.auto_show === true
            onToggled: kcm.set("auto_show", checked)
        }
        FormCard.FormCheckDelegate {
            id: tabletOnlyCheck
            text: i18n("Only in tablet mode")
            // Hidden where tablet mode can't exist — but kept visible if it
            // is on there, so the setting that blocks every open can be found.
            visible: kcm.tabletModeAvailable || checked
            enabled: kcm.settings.auto_show === true
            checked: kcm.settings.auto_show_tablet_only === true
            onToggled: kcm.set("auto_show_tablet_only", checked)
        }
        FormCard.FormTextDelegate {
            visible: !kcm.tabletModeAvailable && tabletOnlyCheck.checked
            text: i18n("This machine can't enter tablet mode — with this on, the keyboard never opens automatically.")
        }
        FormCard.FormTextDelegate {
            visible: !kcm.touchAvailable
            text: i18n("No touchscreen or pen detected — every gesture works with the mouse, but tapping a field to open the keyboard needs touch or stylus input.")
        }
    }

    FormCard.FormHeader {
        title: i18n("Keyboard")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormButtonDelegate {
            text: i18n("Show the keyboard")
            icon.name: "input-keyboard-virtual-on"
            enabled: kcm.running
            onClicked: kcm.sendCommand("--show")
        }
        FormCard.FormButtonDelegate {
            text: i18n("Hide the keyboard")
            icon.name: "input-keyboard-virtual-off"
            enabled: kcm.running
            onClicked: kcm.sendCommand("--hide")
        }
        FormCard.FormButtonDelegate {
            text: i18n("Replay tutorial")
            icon.name: "help-contents"
            enabled: kcm.running
            onClicked: kcm.sendCommand("--tutorial")
        }
        FormCard.FormTextDelegate {
            visible: !kcm.running
            text: i18n("NebulaKeys isn't running — settings apply the next time it starts.")
        }
        FormCard.FormTextDelegate {
            text: i18n("Version")
            description: kcm.version
        }
        FormCard.FormTextDelegate {
            text: i18n("Config file")
            description: kcm.configPath
        }
    }
}
