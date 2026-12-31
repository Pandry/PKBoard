# PKBoard

A small, fast on-screen keyboard for **KDE Plasma on Wayland**, written in Rust.

This was a fork to add features I wanted from NebulaKeys.  
I started off NebulaKeys mainly because I wanted a keyboard like VBoard that could also work during lockscreen; then I got carried away with what I wished.

This is a bit of a shameful thing to me, but I did not look at the code for this repository (at the time of writing, I intend on doing that), and the main reason is that I used this as a means to an end: I just wanted a functional keyboard with some features I wished for a while:

- Floating keyboard that also works on lockscreen
- swipe
- Handwriting recognition
- Theme support

PKBoard is built for **touch screens** — split the board and type with two thumbs — and works just as well with a **mouse** or a **pen**. Touch support is the newer of the two, so feedback from touch screen users is welcome: please [open an issue](../../issues).

It is a fork of [NebulaKeys](https://github.com/GraphicHealer/NebulaKeys) by GraphicHealer and dlnkd, which is itself a fork of [PointKeys](https://github.com/dlnkd/pointkeys) by dlnkd, with deeper Plasma integration and a Samsung-style touch layout. PointKeys was inspired by [vboard](https://github.com/archisman-panigrahi/vboard), but is a separate program.

> **AI disclosure:** most of the code was written by AI coding assistants. Designed and tested by humans.

![PKBoard typing "Can you play some music?" with a mouse: words are clicked from the suggestion strip when offered, and typed for a letter or two when not](docs/demo.gif)

## Features

- **Light on resources:** about 50 MB of memory, an 8 MB binary, and no CPU use when idle. It uses no GUI toolkit: it talks to Wayland directly and draws with tiny-skia and fontdue.
- **A floating panel** you can place anywhere — or a **docked panel** along the bottom, and either one **split** in two for thumb typing. Hold the move grip to switch modes with a slide. A floating panel stays on top, never takes focus from your app, and needs no window rules.
- **Two ways to send keys:**
  - When a text field has focus, text goes through KWin's **input method** (`zwp_input_method_v1`), if PKBoard is KWin's virtual keyboard (see [What the install does](#what-the-install-does)). This way it can type any character, whatever your layout.
  - Shortcuts (Ctrl, Alt or Super + a key), Enter, Backspace, Tab, Esc and the arrow keys are sent as **key presses**, like a real keyboard's. So is all typing in apps that don't support text input, such as games and XWayland apps. Key presses go through KWin's fake-input protocol, so no special permissions are needed. On other compositors they go through `/dev/uinput` instead.
- **Follows your system layout.** Key labels come from your current XKB keymap, and they change when you switch layouts in KDE. Dead keys and AltGr work. Layouts that need the extra key left of Z (`< >` on German and French keyboards) get it. Layouts that use right Alt as AltGr get an AltGr key.
- **Adapts to the field.** A number field gets a phone-style number pad, an email field `@` and `.` keys beside Space, a URL field `/` and `.com` (needs PKBoard in KWin's virtual keyboard slot).
- **Wide space bar.** Leaving out the right Ctrl and right Super keys makes more room for Space. ↑ is directly above ↓, with right Shift next to it. The resize grip is in the bottom-right corner and × is in the top-right corner.
- **Word suggestions,** ranked by how common the word is and by what you type. They fill the strip from the middle out, and a suggestion keeps its place while you keep typing, so it doesn't move away from the pointer.
- **Next-word suggestions.** After a word and a space, it shows words that often come next, such as "are", "to" and "many" after "how". It looks at the last two words: "for" comes after "thank you", but not after "are you". After a full stop it shows words that often start a sentence. It also learns which words you type after which, and after which two. If none of them is the word you want, start typing it: completions that often follow the previous word come first.
- **Your languages, several at once.** Suggestions and swipe typing use all your languages together, so you can write Italian and English without switching (see [Your languages](#your-languages)). English and Italian have a word list of their own. Other languages use the Hunspell dictionary your distribution installs (such as `hunspell-de` or `hunspell-fr`), which doesn't say how common a word is, so suggestions start out rougher and get better as you type.
- **Your own words.** Type a word PKBoard doesn't know and tap it at the right of the strip: from then on it is suggested, swiped and learned like any other, in all your languages (see [Your own words](#your-own-words)).
- Only words from the dictionary, and the ones you added, are learned, and only in text fields that tell PKBoard what kind of field they are and what text is in them, once that text shows the word. So nothing is learned in a password field, or in a terminal such as Konsole, where a password at a `sudo` or `ssh` prompt looks like any other text. **Terminals inside other apps can be an exception:** those of VS Code and other apps built on xterm.js type into a hidden text field, which looks like an ordinary one. Turn off learning before you type a password there. That needs PKBoard to be KWin's virtual keyboard: without it, nothing is learned. Nothing is learned on the lock screen either, or with **Suggest words as I type** off. Turn off **Learn from my typing** in the settings (Typing tab) for suggestions from the built-in dictionary and your own words only: nothing new is learned or offered, and what was learned is kept but not used. **Forget learned words** clears it, but not the words you added yourself.
- **Smart typing:** the first letter of a sentence is capitalized for you, and a double space types `.` and starts the next word with a capital.
- **Emoji picker** — tap ☺ in the strip. The categories are on the left, and your recently used come first.
- **Clipboard:** tap 📋 in the strip for a picker of your recent copies — tap one to paste it. Hold 📋 to open the System Clipboard. After you copy, the strip also shows a chip with the text for a minute; tap it to paste.
- **More panes:** `123` latches a number pad for any field, `?123` opens a symbols pane (default, programming and shell-command presets), and the top row can be F1–F12 or a media-keys row you edit yourself.
- **Gestures:** swipe across the letters to type a word (off by default), slide on Space to move the text cursor, swipe left on ⌫ to delete a word, and hold an arrow to keep the cursor moving. Hold a letter for its alternates — accents, or a symbol — with a corner hint at the one you get when you just let go.
- **Alt codes,** the Windows way: with Alt armed, tap digits — a leading `0` reads the ANSI page, a bare code the OEM page, and `+` starts a Unicode hex code. The character appears in the strip as you type the digits.
- **Voice typing** (off by default): speak, and the words are typed. Recognized on your computer, in English, Italian and most other European languages, after a download of about 35 MB per group of languages.
- **Click and vibration feedback** for key presses (off by default).
- **Themes:** eight built in, and **Match system theme**, which uses your KDE color scheme and changes with it. Any of them can take an accent color of your own, and you can write themes yourself.
- **A settings page** in System Settings → Keyboard → PKBoard, with everything above — and a **Replay tutorial** button for the first-run tour.
- **A tray icon:** tap it to stop the keyboard from opening at text fields, and tap it again to let it. While it is off, the icon is struck through. Its menu has show or hide, **Open by itself at text fields** (the same switch), Settings…, About and Quit. You can also bind `--toggle`, `--show`, `--hide` and `--quit` to keyboard shortcuts.

## Themes

The default is dark:

![PKBoard, default dark theme](docs/screenshot.png)

Choose another under **Theme** in the settings (General tab). **Match system theme** uses your KDE color scheme and changes when you switch schemes. The others are Light, Black (for OLED screens; set the opacity to 100% to keep the panel fully black), High contrast, Sand and Rose (light), and Forest and Dusk (dark).

**Accent color**, below it, replaces the theme's own: the color of an active Shift, the selected item in menus, and the swipe trail. In the config file it is `accent = #rrggbb`, or `accent = theme`. Text on it turns black or white, whichever reads better, and a color too close to the keys to be seen is shifted until it shows.

<table>
<tr>
<td><img src="docs/theme-light.png" alt="Light theme"><br>Light</td>
<td><img src="docs/theme-breeze-dark.png" alt="Match system theme with the Breeze Dark color scheme"><br>Match system theme: Breeze Dark</td>
</tr>
</table>

### Your own themes

A theme is a text file in `~/.config/pkboard/themes` whose name ends in `.theme`. **Open the folder for your own themes** in the settings (General tab) makes the folder, with an example that has every color. Three lines are enough, as in `ocean.theme`:

```ini
name = Ocean
base = dark
accent = #2ec4b6
```

It appears under **Theme** as Ocean; in the config file it is `theme = ocean`, after the file. Save a change to the file and the keyboard follows within about two seconds. `name` is what the settings show, and `base` is the built-in theme that gives every color you leave out: `dark` (if you leave out `base` too), `light`, `black`, `high-contrast`, `sand`, `rose`, `forest` or `dusk`. Lines that start with `#` are comments. Colors are `#rrggbb`:

| Key | What it colors | In dark |
|---|---|---|
| `panel` | The panel behind the keys | `#12161d` |
| `key` | Letters, digits and Space | `#2e3644` |
| `special_key` | Tab, Enter, arrows and the modifiers | `#242b37` |
| `hovered_key` | A key under the mouse | `#3e485a` |
| `pressed_key` | A key held down | `#58657e` |
| `strip` | The suggestions and buttons on top, and the menus | `#1e242f` |
| `text` | Text and icons | `#ecf0f6` |
| `dim_text` | Hints, headings and quieter icons | `#96a0b0` |
| `accent` | Active Shift, the chosen item, outlines and the swipe trail | `#3d7bd9` |
| `accent_text` | Text on the accent | `#ffffff` |
| `ctrl` | Active Ctrl, and its shortcut hints | `#c22828` |
| `super` | Active Super, and its shortcut hints | `#5ac87d` |
| `alt` | Active Alt | `#c86e1e` |
| `fn` | Active Fn | `#9e60d6` |
| `modifier_text` | Text on active Ctrl, Super, Alt and Fn | `#ffffff` |
| `waves` | The waves behind the keys while the microphone listens: 1 to 8 colors | a rainbow |

`waves` is a list with commas, such as `waves = #2ec4b6, #3d7bd9`. The colors run into each other, from the deep sounds on the left to the high ones on the right. While the waves show, the keys between the strip and the bottom row let them through as far as the text on them stays easy to read.

For a light theme, start from a light one. To put a light `key` on a dark base, change `key`, `special_key` and `strip` together: all three share one `text`, which can't be readable on light and dark at once. Give `hovered_key` and `pressed_key` light colors too, so that the text stays readable there.

Where you change what is behind a text but leave out the text's own color, PKBoard turns that text black or white if it would be hard to read there, and leaves it alone if neither is better. For `text` and `dim_text` the keys at rest and the strip decide: changing only `hovered_key`, `pressed_key` or `panel` never changes them. What you set yourself stays as you wrote it, and so do the shortcut hints that active Ctrl and Super put on the keys: they are drawn in `ctrl` and `super`, so pick those to show up on your keys too.

- **A file named as a built-in theme** adjusts that one: `dark.theme` with only `panel = #000000` in it is Dark with a black panel.
- **Mistakes** cost only their own line. The keyboard's log names the file and the line: `journalctl --user -b | grep pkboard:` shows it.
- **If the file is gone** or can't be read, the keyboard uses Dark but remembers your choice, and switches back once the file is there again.
- **For every user of a computer,** put themes in `/usr/local/share/pkboard/themes`, or `/usr/share/pkboard/themes` from a package. A user's own file with the same name comes first. The login screen (`/etc/pkboard/config`) sees only these.

The files can be up to 64 KB, and the settings list the first 100. `pkboard --themes` lists every theme.

## How to use it

The first time PKBoard runs it opens with a short tour of the unusual bits. You can replay it any time with **Replay tutorial** in the settings (General tab) or `pkboard --tutorial`.

**On a touch screen,** tap to click and slide a finger to drag. There is no right-click: to type a capital with one finger, tap Shift to arm it, then tap the letter — or hold Shift with one thumb and type the letters with the other. Two thumbs can overlap: start the next tap before lifting the other thumb. While a finger rests on a key, another one can't hide, move or resize the keyboard by accident. For thumb typing, hold the ✛ grip and slide to **split** — the two halves sit under your thumbs.

**With a pen,** on the screen or on a graphics tablet, tap and drag as with a finger. Hold a button on the pen while you tap for a right-click. The eraser end works like the tip, and how hard you press makes no difference. While the pen is close to the keyboard, fingers and the mouse do nothing there, so a resting hand types nothing. A pen that has not moved for a second and a half, such as one left lying on the screen, no longer counts. To keep the pen from typing, turn off **Type on the keys with a pen** in the settings (Gestures tab), or set `pen_typing = false` in the config file: it then leaves the keys and the emoji alone, and fingers and the mouse work under it as if it weren't there. The strip above the keys, the grips and the menus still take the pen, and so does [writing by hand](#gestures).

When you write by hand with a pen, only the pen writes: your hand and fingers leave no ink, also while you hold the pen still or lift it away for a moment. A finger can write again once the pen has been away for 10 seconds, or if you close the writing area and open it again; the area says so when you try too early. The eraser end takes out the strokes it touches. The buttons on the pen do nothing there.

### Typing

| To do this | Do this |
|---|---|
| Type a key | Tap it or left-click it. |
| Type a shifted character | Arm Shift first (tap it), hold it with another finger, or right-click the key. Or long-press the key and slide up to its cell. |
| Use two fingers on a touch screen | Hold Ctrl with one finger. Tap A and then C with the other to select all and copy. Lift the finger on Ctrl to stop using it. |
| Use a modifier (Shift, Ctrl, Alt) | **Tap** it to arm it for the next key: tap Shift, then click A, to get a capital A. Tap it **again quickly** to lock it (it shows a bright ring), or slowly to turn it off. Tap while locked to turn it off. For a held chord — like Shift with a thumb — just hold it; **right-click** fires it on its own (on Shift, right-click locks caps). |
| Use a modifier that fires (Super, AltGr) | **Tap** it to send it alone, as you would press the real key: tapping Super opens the launcher. **Hold** it to arm it for the next key instead, hold again to lock it, tap to turn it off. (`fn` has no key of its own — a tap always arms it.) This split — taps cycle Shift, Ctrl and Alt; the rest fire — is the **Tap to switch** list in the settings (Typing tab); **Hold to switch (classic)** makes every modifier arm on hold and fire on tap. |
| Accept a suggestion | Click it. It types the rest of the word and a space. If you then type `.` `,` `!` `?` `;` or `:`, the space is removed: you get "hello." and not "hello .". |
| Undo a misclick on the number row | The number row is right below the suggestions. If you hit a number or symbol key instead of a suggestion, press Backspace right after it: the suggestions come back, for the word you were typing or for the next word. |
| Accept a next word | After a word and a space, click one of the words in the strip. It types the word and a space, like a suggestion. Punctuation, Enter or Backspace clears the strip. |
| Type an alt code | Arm or lock Alt, then tap digits: `Alt`+`1` types ☺ (the OEM page), `Alt`+`0`+`1`+`7`+`6` types ° (the ANSI page). `Alt`+`+` opens a hex run for any Unicode point — the strip shows the character as you type. Any non-digit key commits it. |
| Type a letter's accents | Long-press the letter and slide up to the one you want — letting go on the key types the letter itself. The corner hint names the suggested pick when **Hint at touch & hold alternates** is on (Typing tab); symbols already on the board aren't in the popup unless **Hint at symbols already on the board** is too. |

### Your languages

There are two separate things: the **languages** whose words are suggested and swiped, and the **layout**, which decides what is on the keys.

| To do this | Do this |
|---|---|
| Write in two languages | Nothing to switch: with English and Italian both chosen, swipe or type either. The word before tells PKBoard which one is likelier. |
| Choose the languages | **Hold** 🌐, left of Space, and tick them. The menu stays open until you tap outside it, and lists every language that has words. |
| Let PKBoard choose | Pick **Automatic** in that menu (the default). It uses the languages you chose in System Settings → Keyboard → On-Screen Keyboard, and only those. If you chose none there, or your desktop doesn't have that page, it uses the languages of your keyboard layouts. The menu puts a ring around what it found; tapping any language keeps those, ticked. |
| Switch the keyboard layout | **Tap** 🌐, if you have more than one layout in System Settings → Keyboard. KDE switches, so the tray and your real keyboard follow. With one layout, a tap opens the language menu instead. |

Choosing a language adds its words, not its keys: on a US layout, swipe `perche` for "perché", or hold a letter for its accents. The 🌐 key isn't on the lock screen or the login screen.

### Your own words

When you type a word that none of your languages has, such as a name, the rightmost place in the strip shows it with a **+**: from the third letter, once no word it knows starts like that, or else after the space that ends it. So "Pandolfi" is offered while you type it, and "tomo", which could still become "tomorrow", after the space.

| To do this | Do this |
|---|---|
| Add the word | Tap it. It stays as you typed it, with a space after it, and is saved. Nothing is saved without that tap. |
| Take one out again | **Hold** it in the strip (or right-click it), then tap **Remove**. That also forgets every use of it. |
| Edit them all | They are in `~/.local/share/pkboard/personal.txt`, one per line, for all your languages together. Changes count the next time the keyboard opens. Lines that aren't words, such as `# names`, are ignored and kept. The file can be a link to one elsewhere. |

- **What can be added:** 2 to 24 letters, with apostrophes between them. Not what has digits or symbols in it, nor a part of an address or a path. With a hyphen, as in "Jean-Luc", each part is a word of its own, and an article before it ("l'") is left out. A word that only lacks its accents ("perche") isn't offered: tap "perché" instead.
- **Capitals:** "Pandolfi" keeps its capital, except at the start of a sentence, where every word has one. If you added it there, it is offered again when you write it with a capital in the middle of a sentence. More than five letters all in capitals are saved in lowercase.
- **Passwords:** the strip shows what you type only where words can be learned: never in a password field, on the lock or login screen, with suggestions or **Learn from my typing** off, or in a field that doesn't show PKBoard its text, such as Konsole. A terminal inside another app, such as VS Code's, can look like an ordinary text field: there a password you type at a `sudo` prompt **may show in the strip**. Only a tap adds it to your words, but any dictionary word in it can be learned, so turn learning off first. PKBoard can't tell a password prompt there from other text when you speak either, so turn the microphone off first.

### Panes and the clipboard

| To do this | Do this |
|---|---|
| Type emoji | Tap ☺ in the strip. The categories are on the left, 🕘 holds your recently used, and the grid scrolls. Tap ☺ or `ABC` to return. |
| Paste something you copied | Tap 📋 in the strip for a picker of recent copies, and tap one to paste it. **Hold** 📋 to open the System Clipboard instead. Right after you copy, the strip's centre slot shows the text for a minute — tap it to paste it right away. |
| Type numbers | Tap `123` in the strip to pin the number pad; tap `123` or `abc` again to let go. Number fields get the pad automatically. |
| Type symbols | Tap `?123` (left of A). Which pane it opens — default, programming or shell commands — is a setting (Keys tab). |
| Hide a password while typing it | This is on by default; **Hide which keys I press** in the settings (Typing tab) turns it off. In password fields, on the lock screen and on the login screen no character key lights up when you tap it, and Space doesn't leave the symbols (tap `ABC` for that); a line around the keyboard shows that a press registered. Holding a key that has accents or symbols to choose from still opens them above it, so keep to taps if someone is watching. After Alt, digits can still be told from other keys, because Alt stays lit while an altcode is typed. Shift, ⌫ and Enter look as usual. The login screen reads its own settings: to turn it off there, put `hide_password_keys = false` in `/etc/pkboard/config`. |
| Use the top row | It's a media-keys row by default — edit the keys in the settings (Keys tab) or switch it to F1–F12 there. Turn the row off to give the letters the room back. |

### Gestures

| To do this | Do this |
|---|---|
| Move the text cursor | Hold Space and slide left or right. The slide speeds up as it gets longer. |
| Delete a word | Hold ⌫ and slide left — each full slide deletes a word. |
| Swipe a word | Turn on swipe typing (Gestures tab), then slide from letter to letter and lift. The word goes in with a space after it. If it's the wrong one, tap another in the strip, or press ⌫ once to delete it whole in apps that show PKBoard their text. Swipe again after ⌫ and you get the next best word instead. PKBoard also remembers both: a word you replace gives way to the one you picked wherever a swipe could mean either, and one you delete moves down a little. Keeping it when it is right takes that back. The words are in [your languages](#your-languages). Not on the split layout or in password fields. |
| Write words by hand | Turn on handwriting (Gestures tab), then tap the pen in the top strip. Write one or more words, in print or joined up, with a finger, a pen or the mouse, and leave clear gaps between them; the line may slope or bend a little. After a pause they're typed, each with a space after it (0.9 seconds, or set it from 0.5 to 3: longer if you like to think in between); Space types them at once. When the line is full, go on at the left, over the words or below them: those before are typed then. The strip shows the likeliest corrections, also for a word that came out in two: tap one to replace what it's for, wherever that is among the words, or press ⌫ once to delete all that was just typed. Write it again after ⌫ and you get the next best reading; PKBoard remembers corrections as it does for swipes, but on their own. A word it doesn't know is at the end of the strip with a +: tap it to add it to [your own words](#your-own-words). ↶ takes back the last stroke, and ⌫ everything that isn't typed yet. Numbers and punctuation can be written too: `. , ? ! : ; ( ) "` around a word, or on their own right after one, and simple sums and prices. A dot over the word just typed, or a bar through it, is taken for one of its own that came late, and types nothing for two seconds. They're spaced as when you type them, and with auto-capitals on the next sentence gets a capital. If a sign is wrong, the strip offers the word with another one or none. Shift tapped before the pen gives the first word a capital, and so does the start of a sentence with auto-capitals on. `ABC` or the pen goes back to the letters, and × hides the keyboard: each types what is written first. The words are in [your languages](#your-languages), all of them at once, and it works offline. Joined-up writing goes wrong more often than print, and prices and sums more often than words: [how often](tools/handwriting/README.md#figures). Only Latin letters are read, so the pen isn't there while Russian, say, is the only language. When you write with a finger, a hand that rests on the screen is ignored too, but if it lands first and the finger follows in the same moment (0.2 seconds), that stroke is lost, and if it lifts without anything being written, it leaves a dot (↶ removes it). Not in password fields or on the lock screen. |
| Teach it your handwriting | With handwriting on, choose **Teach it my handwriting…** (Gestures tab), or run `pkboard --practise`. It asks for up to 50 short lines, one after the other: words in the languages you use, numbers and equations. Write each as you usually do, then tap **Next**. If a line doesn't look like what was asked for, it asks whether to keep it. **Stop** whenever you like: every line is saved, and the next time it goes on from there. From 20 lines on, PKBoard learns from them in the background when you stop, which takes a minute or two. A fifth of the lines is set aside to check with, and what it learned is used only if it reads those better. English and Italian have lines of their own; other languages in Latin letters get the English ones, as the letters are much the same. Nothing you write there is typed anywhere, and nothing you write elsewhere is stored. If other people write on your computer, turn off **Use what it learned from my handwriting** meanwhile: it probably reads them a little worse with it. **Delete my handwriting practice…** removes the lines and what was learned. [How much it helps](tools/handwriting/README.md#one-persons-writing). |
| Speak instead of typing | Turn on voice typing (Typing tab), then tap the microphone in the top strip and speak. Waves behind the keys show what the microphone picks up: deep sounds lift them on the left, high ones such as "sss" on the right, and louder is higher. What stays the same, such as a fan, sinks back after some seconds. (With the animation speed on Instant in System Settings, only their height changes.) The strip shows what is heard; each sentence is typed when you pause. Tap the microphone again to stop; it also stops after 10 seconds of silence (or 3 to 60), when you go to another text field, when the keyboard closes and when the screen locks. If the app changes or empties the text field by itself, it stops too, and the strip says so. A key you press while speaking waits for the words before it, usually less than a second, and ends the sentence there: pause before it, because in the middle of a sentence it often garbles the words around it. Apps that don't tell PKBoard about their text fields (games, many X11 apps) don't tell it either when you go from one to another: there it keeps typing what you say **into whatever is in front, a password prompt too**, until you tap the microphone or stay silent. ⌫ right after a sentence takes it back. With more than one language on, the one you speak is found by itself and named in the strip; a word or two can be too short to tell. In password fields and in the handwriting practice there is no microphone key; opening the practice drops what wasn't typed yet. `pkboard --voice` does the same as the key. |
| Move the cursor | Tap an arrow key, or hold it to keep moving. With Shift it selects, with Ctrl it goes by words. The speed is the key repeat setting (Advanced tab). |
| Send Home, End, PgUp or PgDn | Tap `fn`, then an arrow key. A setting (Gestures tab) makes holding an arrow do this instead of repeating. |
| Type punctuation fast | Hold `.` and slide to `,` `;` `:` `!` `?` `'` `…`; letting go on the key types the period. |

### The board

| To do this | Do this |
|---|---|
| Move the keyboard | Drag the ✛ grip in the strip. On the floating split, up and down moves both halves, and sideways moves them towards each other or apart. **Hold** it for the mode menu: slide to floating, floating split, docked or docked split, and let go. The pin at the end keeps the keyboard open (see below). |
| Resize the keyboard | Drag the arrow grip in the bottom-right corner. The top-left corner stays in place, and keys may stretch from half to one-and-a-half times square. To resize freely, drag the grip with the right mouse button. Docked, and on the floating split, the grip is in the strip, and the keyboard is shown stretched until you let go: then it is drawn anew at that size. |
| Open it without a text field, for example for a shortcut | Choose **Show** in the tray icon's menu, or run `pkboard --show`. It stays, whatever has focus, until you hide it. Keys go to the window in front. F1 to F12 are in the top row, which is off at first; if it shows media keys, tap `fn` before. While it is docked, windows and Plasma's panel move up to make room. Maximized and tiled windows go back when it closes, but KWin leaves other windows where they were moved, and as small as they were made. |
| Keep it when a text field opened it | **Hold** the ✛ grip and choose the pin at the end: now it stays as if you had opened it yourself. Choose the pin again, and it closes with the text field, or at once if there is none. While the keyboard stays, the grip shows a small pin. If PKBoard isn't KWin's virtual keyboard, there is no pin, as the keyboard never closes by itself. |
| Hide the keyboard | Click `×` (top-right corner), choose **Hide** in the tray icon's menu, or run `pkboard --toggle`. |
| Keep it from opening by itself | Tap the tray icon. The keyboard hides, the icon is struck through, and no text field opens it until you tap the icon again; it remembers this when it restarts. **Show** in the icon's menu and `pkboard --show` still open it, and the lock screen and login screen always have it. The same switch is in the menu: **Open by itself at text fields**. If the keyboard doesn't open at text fields anyway (see below), a tap on the icon shows or hides it instead. |
| Use another monitor | The keyboard opens on the monitor with the pointer, and can't be dragged to another one. Hide it, move the pointer to the other monitor, and show it again. |
| Open it when a text field is touched | Turn on **Show the keyboard when a text field is touched** in the settings (General tab, on by default). The keyboard opens when a text field gets focus and closes when you leave it — unless you opened it yourself, in which case it stays open. This needs PKBoard to be KWin's virtual keyboard, and works in apps that support Wayland text input (most KDE, Qt and GTK apps, and Firefox), not in X11 apps. |
| Unlock the screen | Click **Virtual Keyboard** at the bottom left of the lock screen, or touch the password field: PKBoard opens below it. This needs PKBoard to be KWin's virtual keyboard. On Plasma 6.6 the button opens no on-screen keyboard at all (Plasma's own neither), so touch the password field there; the button works on Plasma 6.8. It doesn't appear on the login screen, which runs as a different user. |

### Settings

Everything else — theme, opacity, docked layout, adaptive panes, the top row, symbols presets, key previews, smart typing, modifier taps, hold-alternates, gesture toggles, click sound and vibration, and the timing knobs — is in **System Settings → Keyboard → PKBoard**, also reachable from the tray's **Settings…**. The five tabs are General (layout and behavior), Keys, Typing, Gestures & Feedback, and Advanced.

Settings are saved in `~/.config/pkboard/config`: position, size, mode, opacity, suggestions, learning, languages, hiding password keys, the top row, adaptive panes, smart typing, gesture toggles, theme, accent color, whether the tray icon's switch is on, and whether the keyboard was showing. If it was showing when you logged out, it shows again at login, unless it is docked, switched off, or a text field had opened it. It always shows the first time it runs.

What it learns is saved in `~/.local/share/pkboard` (or `$XDG_DATA_HOME/pkboard`): words you type in `learned.txt`, pairs of words in `learned_next.txt`, what you type after two words in `learned_phrases.txt`, swipes that got it wrong in `learned_swipes.txt`, and handwriting that was read wrong in `learned_writing.txt`. Languages other than English have their own, such as `learned.it.txt`. A word that two of your languages share is learned in both. `learned_phrases.txt` is for all of them together, because a sentence can mix them; it keeps up to 20,000 phrases, and the ones you typed long ago and seldom make room for new ones. The words you added yourself are in `personal.txt`. The lines you wrote to teach it your handwriting are in `handwriting-practice.txt`, and what it learned from them in `handwriting-learned.bin`. They stay on this computer, only you can read them, and **Forget learned words** leaves them alone. When an update brings a new network, PKBoard learns from the same lines again.

**Voice typing** is off until you turn it on. It then downloads what it needs from [Hugging Face](https://huggingface.co/TelegramMessenger/TinyASR) into `~/.local/share/pkboard/voice`: about 35 MB for each group of languages (English and Italian share one) and 7 MB for all of them, and more when you add a language outside the group. That is the only thing PKBoard downloads. As with any download, Hugging Face sees your internet address, but nothing about you or what you say. The files are checked each time before they're used, and damaged ones are downloaded again. Speech is recognized on your computer. While it listens it takes about 100 MB of memory more. The sound is never saved or sent anywhere, the microphone is on only while its key is lit, and the words you speak aren't learned. You can delete the files in the Typing tab or with `pkboard --delete-voice-files`: both also turn voice typing off, and turning it on again downloads them again. Files for a language you took out of your languages stay until then; the Typing tab counts them.

If a monitor change leaves the keyboard off the screen, it moves back onto the screen, and gets smaller if needed.

## Installing

You need **KDE Plasma 6 in a Wayland session** (the default since Plasma 6.0). To check, open System Settings → About this System, or run `kinfo` in a terminal: **KDE Plasma Version** should start with 6, and **Graphics Platform** should say Wayland.

Tested on Fedora 45 (KDE Plasma Desktop), openSUSE Tumbleweed, Arch Linux, Kubuntu 26.04 and Bazzite (KDE, in Desktop Mode), and on the Steam Deck in desktop mode (SteamOS 3.9, with the touch screen), with Plasma 6.6 to 6.8. Other distributions with Plasma 6 on Wayland should work too. Plasma 5 (for example Kubuntu 24.04) is not supported.

For voice typing you also need `curl`, and `pw-record` (from PipeWire) or `parec` (from PulseAudio). A Plasma desktop usually has them.

### From source

There are no ready-made downloads or packages of PKBoard yet, so you build it yourself. No root is needed: everything goes in your home folder. Building needs Rust 1.89 or newer, a C compiler (Rust uses it to link the program), `pkg-config` and the xkbcommon development package:

```sh
sudo dnf install git cargo pkgconf-pkg-config libxkbcommon-devel     # Fedora
sudo apt install git cargo pkg-config libxkbcommon-dev               # Ubuntu / Debian
sudo zypper install git cargo gcc pkgconf-pkg-config libxkbcommon-devel   # openSUSE
sudo pacman -S --needed git rust base-devel libxkbcommon            # Arch
```

Debian 13's packaged Rust (1.85) is too old. A newer one is in `trixie-backports`, or you can install Rust with [rustup](https://rustup.rs).

Then get the source and run its installer, which builds the program first:

```sh
git clone https://github.com/Pandry/PKBoard
cd PKBoard
./install/install.sh   # this user only (~/.local); add --system for /usr/local
```

### Updating a per-user install

Update your checkout (`git pull`), then run `./install/install.sh` again. Your settings and learned words stay. **About** in the tray menu shows the version that is running, and `~/.local/bin/pkboard --version` the one that is installed. If the installer couldn't confirm that the new version is running, log out and back in. If it couldn't set PKBoard as KWin's virtual keyboard, check **System Settings → Keyboard → Virtual Keyboard**, then run it again.

### Coming from NebulaKeys

PKBoard was called NebulaKeys before. Run `./install/install.sh` as usual: PKBoard replaces an installed NebulaKeys. Its place as KWin's virtual keyboard, your settings, themes, learned words and your own words all go to PKBoard. If you chose another virtual keyboard, that stays.

- **Files move, they aren't copied:** `~/.config/nebulakeys` becomes `~/.config/pkboard`, and `~/.local/share/nebulakeys` becomes `~/.local/share/pkboard`. Nothing already there is replaced; what stays behind for that reason is named. If one of those folders is a link, into your dotfiles for example, the link gets the new name and what it leads to stays as it is.
- **Shortcuts** that call `nebulakeys --toggle` go on working: `~/.local/bin/nebulakeys` is then a link to PKBoard. Without an earlier NebulaKeys there is no such link, and uninstalling PKBoard removes it.
- **Log out and back in** once, for the page in System Settings and in case the old keyboard was still running.
- **Installed for all users** (`--system`): use `--system` again. The login screen's settings move from `/etc/nebulakeys` to `/etc/pkboard`.
- **If PKBoard doesn't start here**, the installer leaves NebulaKeys as your keyboard and says so.
- **To go back to NebulaKeys:** run `./install/install.sh --uninstall`, then rename the two folders back: `mv ~/.config/pkboard ~/.config/nebulakeys` and `mv ~/.local/share/pkboard ~/.local/share/nebulakeys`.
  Then run NebulaKeys' own `install.sh`.
- **From a NebulaKeys package:** removing it empties KWin's virtual keyboard slot. Choose PKBoard once in System Settings → Keyboard → Virtual Keyboard; it takes over your settings and words when it starts.

### What the install does

`install.sh` copies the program and its word lists to `~/.local` (or, with `--system`, to `/usr/local`), and installs `pkboard.desktop`, which asks KWin for its fake-input protocol. It doesn't change your keyboard layout or how your real keyboard types.

When cmake and the KDE development packages are there, it also builds the **PKBoard** page for System Settings → Keyboard (skip it with `--no-kcm`). For a per-user install that needs cmake, a C++ compiler, `extra-cmake-modules` and the KF6/Qt6 development packages, then a log out and back in before the page appears. The page uses the `kirigami-addons` QML module, which comes with Plasma 6; if the page shows up blank, install or update your distribution's `kirigami-addons` package: it needs version 1.15 or newer. A `--system` install also adds the udev rule below.

KWin has one **virtual keyboard** slot (System Settings → Keyboard → Virtual Keyboard). On-screen keyboards use it, and so do input methods such as Fcitx5 and IBus. PKBoard works best in that slot, but it doesn't need it:

- **If the slot is empty** (None), still has your distribution's default, or already has PKBoard, `install.sh` puts PKBoard there. KWin then starts PKBoard when you log in and restarts it if it crashes. After `pkboard --quit`, it stays closed until you log out and back in.
- **If you chose something else for the slot**, such as Fcitx5 or Maliit, `install.sh` leaves it alone. PKBoard then starts at login from `~/.config/autostart` and types everything as key presses.
- To keep the slot free even when it's empty, run `./install/install.sh --no-input-method`.

What you lose without the slot: PKBoard can't tell a password field from any other, so it doesn't learn from your typing at all. It also can't tell when you move to another text field, so a suggestion can carry over from the last one, it can't open by itself when you select a text field, and it can't appear on the lock screen (your distribution's own on-screen keyboard can, if it's in the slot). Everything else works the same.

You can change this later in System Settings → Keyboard → Virtual Keyboard: choose PKBoard to put it in the slot, or choose something else to give the slot back. If you give it back, run `install.sh` again so that PKBoard still starts at login.

#### Only if key presses don't work

If KWin doesn't give PKBoard its fake-input protocol (on another compositor, for example), PKBoard uses `/dev/uinput`, which needs a udev rule. PKBoard shows a notification when this is the case: letters still type, but Enter, Backspace, Tab, Esc, the arrow keys and shortcuts don't. A package includes the rule; for a source install, add it only if you see that notification, because it lets every program you run fake key presses:

```sh
./install/install.sh --udev   # lets your user use /dev/uinput; asks sudo where needed
```

The keys work right away, without logging out.

### Arch Linux package (optional)

If you'd rather have pacman track the files, `packaging/arch/` has a PKGBUILD that installs PKBoard system-wide. It builds the source of a release, so it needs one with its version in the [releases](../../releases); there is none yet. To build a package from your checkout instead (needs podman):

```sh
./install/package-pacman.sh
sudo pacman -U dist/pkboard-*.pkg.tar.zst
```

Then choose PKBoard in System Settings → Keyboard → Virtual Keyboard. To remove it, run `sudo pacman -R pkboard`.

### Uninstalling

```sh
./install/install.sh --uninstall          # stops and removes PKBoard; empties the virtual keyboard slot if PKBoard was in it
./install/install.sh --system --uninstall # removes a system-wide install, including the udev rule
./install/install.sh --udev --uninstall   # removes just the udev rule
```

Your settings, themes and learned words are kept. To remove them too, delete `~/.config/pkboard` and `~/.local/share/pkboard`.

## Layout of the code

| File | What it does |
|---|---|
| `src/main.rs` | Command-line options; passes commands to a running instance; starts the app |
| `src/app.rs` | Wayland setup, pointer input, moving and resizing, key repeat, drawing — including the panes, the clipboard picker, the mode switcher and the first-run tour. Passes the output of `typing.rs` to `sink.rs` |
| `src/sink.rs` | Decides where output goes: the input method when a text field has focus, key presses otherwise. Includes the fallbacks for apps that silently drop or ignore input-method requests |
| `src/language.rs` | The languages, by layout name or locale, and accents |
| `src/language_choice.rs` | Which languages are in use: the first of an ordered list of sources that names one |
| `src/plasma_keyboard.rs` | One of those sources: the choice on KDE's On-Screen Keyboard page |
| `src/language_menu.rs` | The menu that chooses languages on the keyboard |
| `src/word_files.rs` | Finds and loads each language's word lists |
| `src/vocabulary.rs` | The words of all languages in use as one list, ranked together |
| `src/personal.rs` | The words you added: what can be added, and their file |
| `src/word_menu.rs` | The question before one of them is removed |
| `src/hunspell.rs` | Reads the words of an installed Hunspell dictionary |
| `src/pen.rs` | What a pen does, worked out from what the compositor reports about it, and what it may press |
| `src/app/pen_input.rs` | Asks Wayland for pens, and passes what they do to the handlers in `app.rs` |
| `src/wide_drag.rs` | Dragging the docked keyboard and the floating split: the size a resize comes to, and where the picture of the keys goes meanwhile |
| `src/app/wide_drag.rs` | Puts those on the screen, over the keyboard, so that it needn't be drawn at every step |
| `src/app/writing.rs` | The writing area: feeds the pen or finger to `handwriting`, has the words read in the background, and types them |
| `src/app/practising.rs` | The practice that teaches PKBoard a handwriting: its pane and keys, and learning in the background |
| `src/app/voice.rs` | The microphone key and the strip while you speak: does what `voice/dictation.rs` decides, and types the words |
| `src/swipe.rs` | Swipe typing: finds the words a finger's path over the letters fits best |
| `src/handwriting/` | Reading handwritten words: `ink.rs` collects the strokes, `press.rs` says what other keys do to them, `queue.rs` keeps what is typed in order while they are read, `straight.rs` levels a line that slopes, bends or leans, `phrase.rs` decides where one word ends and the next begins, with `pieces.rs` for the parts of the line that may be a word and `join.rs` for signs and hyphens that belong to one, `picture.rs` draws the line for the network that `network.rs` runs, `dictionary.rs` prepares the words, `decode.rs` finds those that fit, `spelled.rs` reads what is in no dictionary, and `alone.rs` a sign on its own. Learning somebody's handwriting: `practice.rs` says what is asked and what the keys do, `prompts.rs` chooses the lines, `samples.rs` keeps what was written, `learning.rs` learns from it, with `gradient.rs` and `teach.rs` for changing the network, `others.rs` for lines by other people, and `verdict.rs` to decide whether it helped, and `learned.rs` keeps the result. `wide.rs` has the inner loops |
| `src/voice/` | Voice typing. `engine.rs` says what a speech recognizer has to do and lists them; `tinyasr.rs` is the one there is. `dictation.rs` decides what happens when, without doing any of it. `store.rs`, `download.rs` and `fetch.rs` get the files; `microphone.rs` records, `levels.rs` says how loud it is, and `activity.rs` whether that is speech; for the waves, `bands.rs` measures how much of it is at which pitch, and `balance.rs` evens that out. All listening is done by a second process (`worker.rs`, `link.rs`, `wire.rs`), so that a fault there leaves the keyboard running; `helper.rs` makes sure that no program started for this outlives its use |
| `src/waves/`, `src/app/waves.rs` | The waves behind the keys while the microphone listens: `shape.rs` says how high they are at each pitch, `paint.rs` paints them, and `app/waves.rs` puts them on the screen without drawing the keyboard again |
| `src/discretion.rs` | What may be shown of a press while a password is typed |
| `src/typing.rs` | Decides what a click types: modifiers, Caps Lock, the current and previous word, accepted suggestions, alt codes, and what gets learned. It has no Wayland code, so it can be tested directly |
| `src/altcodes.rs` | The Alt + digits character tables: the ANSI page (Windows-1252), the OEM page (CP437), and Unicode past 255 |
| `src/keymap.rs` | The current XKB keymap: key labels, which keystrokes type a character, dead keys, and whether the layout needs the extra key left of Z |
| `src/layout.rs` | The key grid: the top row and the other rows, with the extra key and AltGr when needed; 15 units wide. Also where each key, suggestion and grip is on the panel, the suggestion strip's centre-out sizing, and the sizes for resizing |
| `src/modifiers.rs` | Armed and locked modifiers (changed by long-press or right-click) |
| `src/next_lists.rs` | The built-in lists of common next words, read from `next.bin` |
| `src/phrases.rs` | What you typed after which two words |
| `src/corrections.rs` | What swipes got wrong, and how much that counts |
| `src/predict.rs` | Word suggestions ranked by frequency, next-word suggestions, and learning |
| `src/render.rs` | Rounded rectangles, icons, glyph cache |
| `src/icons.rs` | Icon-theme lookups for key labels (the Super key's launcher logo, media-row glyphs) via `freedesktop-icons` and `resvg` |
| `src/themes.rs` | Which themes there are, and the one in use: finds the theme files and notices when one changes |
| `src/theme_file.rs` | Reads a theme file, and writes the example |
| `src/theme.rs` | The built-in themes, one entry each; the accent color; and the Match system theme option, made from the KDE color scheme. If a scheme puts keys too close to the panel color or makes text hard to read, it adjusts them |
| `src/feedback.rs` | Click sound and vibration on key press |
| `src/keys.rs` | Sends key presses through KWin's fake-input protocol, or through `uinput.rs` if KWin doesn't offer it |
| `src/uinput.rs` | Virtual keyboard device through `/dev/uinput`. If it can't be opened, it tries again when a key needs it |
| `src/opening.rs` | Whether the keyboard may open by itself now, and what a tap on the tray icon does |
| `src/tray.rs` | Tray icon and menu; About dialog (with kdialog) |
| `src/tray_icon.rs`, `assets/tray/` | The tray icon's drawings, on and off, in the panel's color |
| `src/kde.rs` | Follows KDE's keyboard layout, light or dark setting, and color scheme; watches the clipboard; asks KWin to relaunch it as the input method when started without the protocol; sends notifications |
| `src/ipc.rs` | Socket that makes sure only one copy runs, and handles `--toggle`, `--show`, `--hide`, `--reload`, `--forget`, `--practise`, `--delete-practice`, `--tutorial`, `--voice`, `--quit` |
| `src/config.rs` | Settings file |
| `src/upgrade.rs` | Takes over from NebulaKeys: ends it, and moves its settings and words |
| `layouts/` | The extra panes as key lists: numpad, symbols presets, handwriting and its practice, email, URL, emoji categories |
| `assets/emoji/` | Twemoji SVG artwork for the emoji picker |
| `data/words.txt`, `data/words.it.txt` | English and Italian word lists with frequencies, for suggestions |
| `data/next.bin`, `data/next.it.bin` | Common next words: up to 50 after one word or at a sentence's start, up to five after two |
| `data/handwriting.bin` | The network that reads handwriting, built into the program (1.1 MB) |
| `data/handwriting-others.bin` | 340 lines by the people it was trained on, so that it doesn't forget them while it learns your writing. Built into the program (0.2 MB) |
| `data/practice.txt` | The lines it asks you to write |
| `data/LICENSES` | The licenses of the data files, installed with them |
| `third_party/tinyasr/` | The speech recognizer's own code, unchanged, with a `Cargo.toml` of ours above it: see `third_party/README.md` |
| `tools/handwriting/` | Everything to make `data/handwriting.bin` again and measure it, from the downloads on: see its own README |
| `tools/build_words.py` | Builds `data/words.it.txt` from FrequencyWords' Italian list |
| `tools/next_words/` | Downloads the text for the `next` files, builds, shows and measures them |
| `packaging/arch/` | PKGBUILD for Arch Linux (system-wide install with pacman) |
| `install/` | `install.sh` (installs and registers with KWin), the optional uinput udev rule, and `package.sh` (builds the release tarball) |
| `kcm/` | The System Settings page (C++/QML, built by `install.sh` when the KDE development packages are there) |

`pkboard --render-png FILE [theme] [typed-word]` (themes by their config names, such as `dark`, `system-colors` or a file of yours; without a FILE it lists them) draws the keyboard with default settings to a PNG file. `docs/screenshot.png` was made with `--render-png docs/screenshot.png dark hel`, and the `docs/theme-*.png` images the same way with `light` or `system-colors` (with that color scheme active). `PKBOARD_TOUR_STEP=N` renders the tour's card N instead. `docs/numpad.png` and `docs/emoji.png`, which `packaging/pkboard.metainfo.xml` shows in software centers, and `docs/demo.gif` are pictures of the running keyboard.

`cargo test` types every character through real XKB layouts and checks the result: US, US-International, German (with and without dead keys), French, Swedish, Russian, and setups with more than one layout, each with Caps Lock on and off. It also checks which layouts get the extra key left of Z. Finally, it simulates clicks through `src/typing.rs` on real layouts: Shift and Shift lock, Caps Lock, Ctrl shortcuts, AltGr, Backspace, dead keys, suggestions, next words, and what gets learned.

The tests need the XKB layout data and libX11's compose tables, which a desktop with Plasma already has (on Debian and Ubuntu: `xkb-data` and `libx11-data`).

`python3 tests/smoke.py` clicks, touches and taps the built program with a pen (`cargo build --release` first) on a small simulated Wayland display, and checks the text, key presses and learned words that come out. The simulated text fields can report late or in steps, as Firefox does. It needs no desktop and uses a temporary home folder.

`bash tests/installer.sh` tests `install/install.sh` in a temporary home folder, with stand-ins for KDE's config tools, so it doesn't change your desktop. It covers a first install, an upgrade, uninstalling, a slot that holds the distribution's default or another input method, `--no-input-method`, `--system` and `--udev` installs into a staging root, a custom `XDG_DATA_HOME`, a binary that doesn't run or doesn't build, and replacing an installed NebulaKeys (`tests/nebulakeys-install.sh` is its last installer). With a built program as its argument, that program moves the files.

GitHub Actions runs the tests on Rust 1.89 (the minimum) and on stable, with Clippy, `cargo fmt --check` and the installer tests (`.github/workflows/ci.yml`).

## Credits

- PKBoard is a fork of [NebulaKeys](https://github.com/GraphicHealer/NebulaKeys) by GraphicHealer and dlnkd.
- `data/words.txt` comes from [FrequencyWords](https://github.com/hermitdave/FrequencyWords) by Hermit Dave (the English 50k list, made from OpenSubtitles). It is licensed **[CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/)**. It was filtered against the Hunspell en_US dictionary, and common contractions were added. Slurs were taken out, so they're never suggested or learned. You can still type them.
- `data/words.it.txt` comes from the Italian 50k list of the same project, under the same license. `tools/build_words.py` made it: it kept the words that the Hunspell it_IT dictionary knows, put missing accents back, and took out slurs.
- `data/next.bin` and `data/next.it.bin` list the words that most often come after one word, after two, and at the start of a sentence. They were counted in the English and Italian sentences of [Tatoeba](https://tatoeba.org) and their authors, licensed **[CC BY 2.0 FR](https://creativecommons.org/licenses/by/2.0/fr/deed.en)**; the English one also in [OpenAssistant Conversations](https://huggingface.co/datasets/OpenAssistant/oasst1) (OASST1), licensed **[Apache 2.0](https://www.apache.org/licenses/LICENSE-2.0)**, and in the English sentences of [Common Voice](https://github.com/common-voice/common-voice), **[CC0](https://creativecommons.org/publicdomain/zero/1.0/)**. Names (Tatoeba uses "Tom" and "Mary" in many sentences), and words nobody should be offered unasked, were left out. `tools/next_words/` rebuilds them.
- `data/handwriting.bin` was trained by `tools/handwriting/` on two collections, both licensed **[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)**: [UJI Pen Characters (Version 2)](https://doi.org/10.24432/C5FG8S) by F. Prat, M. Castro, D. Llorens, A. Marzal and J. Vilar, letters and digits that 60 people wrote by hand; and [PluColl, the UNIPEN/NICI/HP data collection of Summer/Autumn 1994](https://doi.org/10.5281/zenodo.7894283) by L. Schomaker, 210 words that 43 people wrote by hand. The writing was changed for training: cut up, put together into other words, bent and slanted. On your computer it is trained further only with the lines you write in the practice, if you do. `data/handwriting-others.bin`, `tests/ink.txt`, `tests/unclear.txt` and `tests/pictures.txt` were made from the same data.
- Voice typing uses [TinyASR](https://github.com/dkaraush/tinyasr), licensed **[Apache 2.0](https://www.apache.org/licenses/LICENSE-2.0)**, whose code is in `third_party/tinyasr`. The files it downloads have the same license. They were trained mainly on [YODAS v3](https://huggingface.co/datasets/espnet/yodas3) (ESPnet, [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/)), and include [Silero VAD](https://github.com/snakers4/silero-vad) (MIT).
- `assets/emoji/` is [Twemoji](https://github.com/jdecked/twemoji), licensed **[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)**. Copyright Twitter, Inc. and other contributors.
- Inspired by [vboard](https://github.com/archisman-panigrahi/vboard) by mdev588 and Archisman Panigrahi. No code from it is used.

## License

The code is © 2026 GraphicHealer and dlnkd, licensed under the [MIT License](LICENSE). The data files keep their own licenses: `data/words.txt` and `data/words.it.txt` are [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/), `data/next.bin` and `data/next.it.bin` come from text under [CC BY 2.0 FR](https://creativecommons.org/licenses/by/2.0/fr/deed.en), [Apache 2.0](https://www.apache.org/licenses/LICENSE-2.0) and [CC0](https://creativecommons.org/publicdomain/zero/1.0/), and `data/handwriting.bin`, `data/handwriting-others.bin`, `tests/ink.txt`, `tests/unclear.txt`, `tests/pictures.txt` and `assets/emoji/` are [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) (see Credits).
