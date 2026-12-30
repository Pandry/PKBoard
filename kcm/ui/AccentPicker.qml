/**
 * SPDX-FileCopyrightText: 2026 GraphicHealer
 *
 * SPDX-License-Identifier: MIT
 */

import QtQuick

import org.kde.kirigamiaddons.formcard as FormCard

// The accent color's row: a swatch that opens the desktop's color dialog.
FormCard.FormColorDelegate {
    id: picker

    // The saved color as #rrggbb, or "" without one.
    required property string accent
    readonly property color saved: accent !== "" ? accent : "transparent"

    text: i18n("Custom accent color")
    // The dialog assigns `color`, which would end a plain binding: this one
    // still follows the setting afterwards (Defaults, for one).
    Binding on color {
        value: picker.saved
    }
    // Only what the user picked, not the setting arriving here.
    onColorChanged: {
        if (!Qt.colorEqual(color, saved)) {
            // The last six digits: a color with alpha prints as #aarrggbb.
            kcm.set("accent", "#" + color.toString().slice(-6))
        }
    }
}
