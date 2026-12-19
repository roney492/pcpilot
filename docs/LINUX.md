# Linux (Ubuntu)

Read this when you touch the Linux build, or before a release that includes the `.deb`.

## TL;DR

PC Pilot builds for Ubuntu 22.04 and later (x86_64, AVX2) from the same source. The model, prompt and grammar are unchanged. The verification gate (`harness/`) is Windows only, so "done" on Linux means: CI is green, `--eval` passes on the machine, and the checklist below is ticked.

## What does what

| Feature | Windows | Linux |
|---|---|---|
| Shutdown, restart | `shutdown /s /r /a` | logind `ScheduleShutdown` through `busctl` |
| Sleep | `SetSuspendState` | `systemctl suspend` |
| Timed jobs | Task Scheduler | systemd user timers (run only while signed in) |
| Installed apps, launch | `Get-StartApps`, `explorer` | `.desktop` files, `gio launch` |
| Websites | `explorer` | `gio open` |
| Volume | Core Audio | `pactl` |
| Disk, memory, battery, uptime | Win32 | `statvfs`, `/proc`, `/sys` |
| Theme, animations, clock | registry, Win32 | `gsettings` |
| Tray, one copy | Win32 | GTK appindicator (no click: "Open" is in the menu), a lock file and a `raise` file |
| Start at sign-in | `Run` registry value | `~/.config/autostart/pcpilot.desktop` |
| Crash history ("why did chrome crash", "why did my PC restart") | Application and System event logs | `journalctl` and Ubuntu's `/var/crash` reports, read only (`linuxlog.rs`) |
| Close apps, network questions, "why is my PC slow", floating button, voice | yes | not yet |

On Wayland the window runs through XWayland, because Wayland lets no app hide or place its own window.

## Manual checklist

Run with a scratch `PCPILOT_DATA_DIR`. None of these needs a real shutdown or restart.

- [ ] Ubuntu 22.04 (X11) and 24.04 (Wayland): the `.deb` installs, PC Pilot is in the app grid, the window opens with the right icon in the dock.
- [ ] Tray icon shows. Close hides the window. "Open PC Pilot" shows it. "Quit PC Pilot" exits.
- [ ] Starting PC Pilot again while it runs brings the window forward.
- [ ] Turn on "Start PC Pilot when I sign in", sign out and in: it is in the tray, with no window.
- [ ] Set the volume, open an app, open a website.
- [ ] "open Files in 2 minutes": `systemctl --user list-timers` shows it, it opens on time, and the unit files in `~/.config/systemd/user` are gone afterwards.
- [ ] Schedule something, then "cancel": the timer is gone.
- [ ] "close chrome", "why is my internet slow" and "why is my pc slow" say they aren't available on Linux yet.
- [ ] Crash history, with your own account (it must be in the `adm` group, which Ubuntu does by default): "what crashed", "why did firefox crash" and "why did my PC restart by itself" answer from the journal. After `sleep 100 & kill -SEGV $!` the journal and `coredumpctl list` show it, and "what crashed" names `sleep`. With `journalctl -b -1` empty (no persistent journal) the answer says how to turn it on.
- [ ] Paste a few lines of `sudo dmesg -T` or a file from `/var/crash` into the chat: it is explained without the model. "where is the crash log on ubuntu" lists the places to look.
- [ ] With `PCPILOT_DRY_RUN=1`: "shut down in 10 minutes" and "sleep" log `busctl` and `systemctl` lines and do nothing.
