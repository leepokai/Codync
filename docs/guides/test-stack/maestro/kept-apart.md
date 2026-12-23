---
description: Read before you start maestro yourself or change how maestro-run.mjs starts it, on ports, adb, homes and logs.
---
# What the runner keeps apart

Each phone gets a Maestro process of its own, and the runner keeps apart what two of them would share (read in the source of Maestro 2.14.0), so never start a `maestro` beside it:

| Shared | What goes wrong | What the runner does |
| --- | --- | --- |
| The iPhone driver's port (simulators share the Mac's network) | Maestro takes a driver that already answers there for its own and drives the other simulator | A port for each phone, from 28100 up (`--driver-host-port`), passing over one that answers: a killed run's |
| The adb server's list of phones | While any emulator boots or shuts down the list comes back empty: "Device … was requested, but it is not connected". A phone that isn't listed is replaced by the first one Maestro finds | Starts Maestro once adb reaches every phone it lists, and starts it again when it still didn't find its own; `--host localhost` keeps it from taking another. An Android phone plugged in but not authorized stops every run: the runner names it. Don't go to the emulator's own adb port (`--port`): the emulator drops that connection in the middle of a large file, and Maestro reads the whole app off the phone each time it opens it (226 MB for the debug build; on a new emulator four runs of four ended so, 2026-12-23) |
| `~/.maestro` | The phones being driven are noted there: a second run finds the first's note and opens no driver. The tools Maestro brings are written there at every start | A home folder for each process (`-Duser.home`), deleted after it; only the adb key and the crash reports are the computer's |
| Logs and reports, in folders named by the second | Two runs in one folder | A folder for each process in `~/.maestro/tests`, named after its time, sandbox and phone |
