# UI

Read this when you change the look, an icon, a string on screen, the window or its title, or take screenshots.

## Themes and palette (`ui.rs`, `Pal`)

- **Night Flight** (dark) and **Daylight** (light). Settings offers System (default; follows the Windows "app mode" setting), Dark and Light.
- Brand colours: accent `#2DA8FF` to accent2 `#22E0D0` (a left-to-right gradient), text on it `#04101F`. Night Flight surfaces: bg `#060B16`, sidebar `#0A1222`, panel `#0E1729`, card `#131F38`, text `#E8EEFB`. Daylight: bg `#F4F8FE`, panel `#F8FBFF`, card `#FFFFFF`, text `#0F1B33`.
- Fields: `bg sidebar panel header border card card_border active input accent accent2 accent_ink focus on_accent text text2 muted ok warn warn_bg danger`. `accent_ink` and `focus` are deeper in Daylight so thin lines stay readable.
- The unit test `text_contrast_meets_wcag_in_both_themes` fails if text drops under 4.5:1 on any surface, or the focus ring, accent ink or card border get too faint. A palette change must keep it green.
- **Report card** (`ui::report_card`, see ARCHITECTURE.md): the answer to a troubleshooting question. Level colours are `ok` (good), `warn` (worth a look) and `danger` (needs attention), used for the dot, the bar and the value; the level is also written (the pill, and each row's accessible label). The bars grow in one after another like the memory bars. A unit test draws it headless in both themes; `--screenshot` has no scene for it yet.
- **Ask Claude** (`offer_ui` in `main.rs`, `claude_card` in Settings, see ARCHITECTURE.md): an outline button under an answer; pressing it opens a card, "Send this to Claude?", with the exact text and Send and Cancel. Nothing is sent before Send. In Settings, Model & data, the switch is off by default, and the key field is masked.
- Fonts: Segoe UI and Segoe UI Semibold, read from the Windows fonts folder at start; egui's own font if they are missing. Icons are drawn in code (`Icon`), not a font.
- The title bar follows the theme through DWM (colours need Windows 11; best effort).

## Window

- The title must be exactly `PC Pilot` (`ui::WINDOW_TITLE`). Three things find the window by it: `style_title_bar` (`FindWindowW`), the tray (hide, show, and raising the first copy on a second launch) and gate G12. Changing it breaks all three.
- Default 980x680, minimum 720x520. Under 760 px wide the sidebar folds behind the Menu button.
- Buttons: 40 px tall, radius 10, a crisp one-physical-pixel border. Hover (150 ms) lifts 1 px with a glow; press (80 ms) shrinks 3%; a 2 px focus ring appears only after Tab, not after a click. Yes and Cancel must stay the same size (G14).
- Idle cost matters, because the app lives in the tray: animations repaint only while the window has focus, and the main loop repaints on a timer only while something is pending, thinking or busy. Do not add an always-on repaint.
- Motion: `ui::ambient` (three soft glows and a few rising specks behind the chat and the sidebar), `ui::typed` (an answer is written out left to right using the line breaks of the finished text, so nothing jumps), the user bubble flying in, the memory bars growing, the accent-gradient thinking dots, and the floating button. They run only while the window is focused and only if Windows animations are on (`ui::motion_ok`); screenshots draw one still frame. Keep any new motion inside those two rules.
- Sidebar rows: the bin is always registered (so keyboard and screen-reader users reach it) and drawn while the pointer is on the row. Test hover with `ui.rect_contains_pointer(row)`, not `response.hovered()`: egui says a row is not hovered while a button on top of it is, which made the bin vanish as the pointer reached it.
- The PC Pilot mark appears beside every answer; a new launch opens a new chat (`app.cur = None`), the older ones stay in the sidebar.

## Brand mark

A monitor with pilot wings (three feathers a side), on the accent gradient tile, with a small heading arrow on the screen.
- `python res\make_icon.py res` (Pillow) writes `icon.ico` (16 to 256 px), `icon-128.png` (window icon) and `icon-32.png` (tray). `main.rs` and `tray.rs` embed the PNGs with `include_bytes!`; `res/pcpilot.rc` embeds the `.ico` in the exe.
- `ui::mark` draws the same shapes from the same 0 to 1 coordinates. Change both together, regenerate, rebuild. At 32 px and below `make_icon.py` uses simpler wings (and no arrow under 32 px); `ui::mark` matches the large version only.
- `assets/hero.svg` (the README banner) shows the mark too and is edited by hand.

## Accessible names (AccessKit)

- Dropdowns (`ui::dropdown`) open a rounded card as wide as 216 px, right-aligned under the button, with 38 px rows (`menu_row`): soft highlight under the pointer, a tick and accent text on the choice in use. First-run Start is disabled (with a hint and a tooltip) until the model file exists.
- eframe's `accesskit` feature is on by default. Every custom widget sets `widget_info` with a role and a name: buttons, toggles (checkbox), dropdowns (combo box), chips and pills.
- An icon-only button is named by `icon_name` (Menu, Back, New chat, Send, Settings, Delete). A new icon-only button needs an entry there, or it is just "Button" and G13 fails.
- A widget that leaves the tree stays behind as a nameless container (`watch` and `end_frame`), because UI Automation clients trip over elements that vanish between listing and asking. New widgets should call `watch` (the `states` helper does).
- Every visible string starts with a capital and says "PC Pilot", never "pcpilot" (G10, G13, and a unit test). Shape text through `text.rs`.

## Screenshots

`pcpilot.exe --screenshot out.png --scene confirm --theme dark --size 980x680 --scale 1.25` renders one scene and exits.
- **It opens a real window on the desktop**, so ask first. It turns vsync off so it does not wait.
- Scenes: `firstrun firstrun_bottom history chat confirm pending download settings empty memory disabled`, scripted `flow start focus` (they save only into an explicit `PCPILOT_DATA_DIR`; `flow` may use the real model unless `PCPILOT_FAKE_MODEL=1`), and `anim animmsg` (give a folder; writes `frame_0..5.png`). `--hover`, `--press` and `--focus` take a button label such as `yes`.
- Scenes use a fixed evening (21:40) and sample data, so "Tomorrow at 04:00, in 6 hours 20 minutes" stays the same.
- Tracked: the 980x680 scenes and `buttons_states.png` in `screenshots/`. The 720x520 files, `frames_*` and focus, hover and press shots are gitignored. The README embeds five of them. By file time they predate the new mark: regenerate them before the next release.

## Settings: tabs

`settings()` (`main.rs`) shows a `SettingsTab` row (Permissions, Appearance, Startup, Model & data) in its own top panel, under the Back/Settings header; `Act::SettingsTab` switches it and clears any open "Reset PC Pilot?" card. It always opens on Permissions. The floating button switch (Windows only) lives under Startup, next to sign-in, not Appearance.

### Settings: Startup

"Start PC Pilot when I sign in" (`autostart.rs`, a `ui::switch_row`). Off by default. The switch shows what the system will really do: it is off if the entry points at another copy of the exe or was disabled outside the app. At sign-in the app gets `--autostart` and goes to the tray on its second frame (the first frame always shows the window); it stays on screen if first run is not finished or there is no tray.

## Hide and show (winit gotcha)

This section is about Windows. On Linux, `tray_linux.rs` uses `ViewportCommand::Visible` for both.

Hide with Win32 `ShowWindow(SW_HIDE)` (`tray::hide_own`), show with `SW_SHOW`, `SW_RESTORE` and `SetForegroundWindow` (`tray::raise`). Do not use egui's `ViewportCommand::Visible(false)`: winit remembers its own visible flag, so after a window is shown through Win32 the next `Visible(false)` is ignored. The X button sends `CancelClose` and hides; only the tray's Quit sets `quitting` and closes.
