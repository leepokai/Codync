# codync-computer

Operating the computer a program runs on, with no policy in it: who may do it, when, and what may be typed where are
the caller's decisions (in Codync, `host/src/screen/`).

| Module | macOS | Windows | Linux |
| --- | --- | --- | --- |
| `cua` | the driver's tools, through a connection the caller implements (`Driver`) | a `cua-driver` daemon it starts (`Daemon`) | the same, on X11 and Sway |
| `atspi` | | | the focused field: its app, whether it's a password field, the web page around it |
| `uia` | | the same, and writing into that very control | |
| `session` | | | whether a desktop runs, and whether the driver works on it |

```rust,ignore
let driver = cua::Daemon::new(data_dir, "my-app-cua");
let windows = cua::call(&driver, "my-session", "list_windows", json!({})).await?;
```

Not published on its own yet.
