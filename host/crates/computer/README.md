# codync-computer

Operating the computer a program runs on, with no policy in it: who may do it, when, and what may be typed where are
the caller's decisions (in Codync, `host/src/screen/`).

| Module | macOS | Windows | Linux |
| --- | --- | --- | --- |
| `cua` | the driver's tools, through a connection the caller implements (`Driver`) | a `cua-driver` daemon it starts (`Daemon`) | the same, on X11 and Sway |
| `portal`, `input` (feature `portal`) | | | GNOME and KDE: one RemoteDesktop and ScreenCast session, its streams' PipeWire connection, pointer and keyboard |
| `atspi` | | | the focused field: its app, whether it's a password field, the web page around it; the active window's tree |
| `uia` | | the same, and writing into that very control | |
| `session` | | | whether a desktop runs, whether the driver works on it, opening an app |

```rust,ignore
let driver = cua::Daemon::new(data_dir, "my-app-cua");
let windows = cua::call(&driver, "my-session", "list_windows", json!({})).await?;
```

Not published on its own yet.
