/**
 * SPDX-FileCopyrightText: 2026 GraphicHealer
 *
 * SPDX-License-Identifier: MIT
 */

import QtQuick
import QtQuick.Layouts

import org.kde.kirigami as Kirigami
import org.kde.kirigamiaddons.formcard as FormCard

Item {
    implicitWidth: column.implicitWidth
    implicitHeight: column.implicitHeight

    Kirigami.PromptDialog {
        id: deleteDialog
        title: i18n("Delete my handwriting practice")
        subtitle: i18n("Delete the lines you wrote, and what PKBoard learned from them? It reads your writing as it did at first.")
        standardButtons: Kirigami.Dialog.Ok | Kirigami.Dialog.Cancel
        onAccepted: kcm.deletePractice()
    }

    ColumnLayout {
        id: column
        width: parent.width
        spacing: 0

    FormCard.FormHeader {
        title: i18n("Gestures")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormCheckDelegate {
            text: i18n("Swipe from letter to letter to type a word (not on the split layout)")
            checked: kcm.settings.swipe_typing === true
            onToggled: kcm.set("swipe_typing", checked)
        }
        FormCard.FormCheckDelegate {
            text: i18n("Type on the keys with a pen")
            description: i18n("When off, a pen still works the strip, the grips and the menus, and writes by hand")
            checked: kcm.settings.pen_typing === true
            onToggled: kcm.set("pen_typing", checked)
        }
        FormCard.FormCheckDelegate {
            text: i18n("Write words by hand: a pen key in the top strip opens the writing area")
            checked: kcm.settings.handwriting === true
            onToggled: kcm.set("handwriting", checked)
        }
        FormCard.FormSpinBoxDelegate {
            label: i18n("Type written words after a pause of (ms)")
            visible: kcm.settings.handwriting === true
            from: 500
            to: 3000
            stepSize: 100
            value: kcm.settings.handwriting_pause_ms ?? 900
            onValueModified: kcm.set("handwriting_pause_ms", value)
        }
        FormCard.FormButtonDelegate {
            text: i18n("Teach it my handwriting…")
            description: i18n("Asks you to write about 50 lines, now or in several goes. It learns nothing before you have written 20. They stay on this computer.")
            icon.name: "draw-freehand"
            visible: kcm.settings.handwriting === true
            enabled: kcm.running
            onClicked: kcm.sendCommand("--practise")
        }
        FormCard.FormCheckDelegate {
            text: i18n("Use what it learned from my handwriting")
            description: i18n("Turn it off while somebody else writes here")
            visible: kcm.settings.handwriting === true
            checked: kcm.settings.handwriting_learned === true
            onToggled: kcm.set("handwriting_learned", checked)
        }
        FormCard.FormButtonDelegate {
            text: i18n("Delete my handwriting practice…")
            icon.name: "edit-clear-history"
            onClicked: deleteDialog.open()
        }
        FormCard.FormCheckDelegate {
            text: i18n("Slide on the spacebar to move the cursor")
            checked: kcm.settings.spacebar_cursor === true
            onToggled: kcm.set("spacebar_cursor", checked)
        }
        FormCard.FormCheckDelegate {
            text: i18n("Speed up as the slide gets longer")
            visible: kcm.settings.spacebar_cursor === true
            checked: kcm.settings.spacebar_accel === true
            onToggled: kcm.set("spacebar_accel", checked)
        }
        FormCard.FormCheckDelegate {
            text: i18n("Slide left on Backspace to delete a word")
            checked: kcm.settings.backspace_swipe === true
            onToggled: kcm.set("backspace_swipe", checked)
        }
        FormCard.FormCheckDelegate {
            text: i18n("Hold an arrow for Home/End/PgUp/PgDn instead of repeating it")
            checked: kcm.settings.arrow_hold_nav === true
            onToggled: kcm.set("arrow_hold_nav", checked)
        }
    }

    FormCard.FormHeader {
        title: i18n("Feedback")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormCheckDelegate {
            visible: kcm.soundAvailable
            text: i18n("Click sound on key press")
            checked: kcm.settings.key_sound === true
            onToggled: kcm.set("key_sound", checked)
        }
        FormCard.FormSliderDelegate {
            visible: kcm.soundAvailable
            enabled: kcm.settings.key_sound === true
            label: i18n("Volume:")
            from: 0
            to: 100
            stepSize: 5
            value: kcm.settings.key_sound_volume ?? 50
            valueText: value + "%"
            onMoved: kcm.set("key_sound_volume", Math.round(value))
        }
        FormCard.FormCheckDelegate {
            visible: kcm.vibrateAvailable
            text: i18n("Vibrate on key press")
            checked: kcm.settings.key_vibrate === true
            onToggled: kcm.set("key_vibrate", checked)
        }
        FormCard.FormTextDelegate {
            visible: !kcm.soundAvailable || !kcm.vibrateAvailable
            text: !kcm.soundAvailable && !kcm.vibrateAvailable
                ? i18n("No audio player (pw-play, paplay or aplay) and no vibration hardware or feedbackd service found — feedback is unavailable on this system.")
                : (!kcm.soundAvailable
                    ? i18n("No audio player found (pw-play, paplay or aplay) — key sounds can't play on this system.")
                    : i18n("No vibration hardware or feedbackd service found — vibration has no effect on this system."))
        }
    }
    }
}
