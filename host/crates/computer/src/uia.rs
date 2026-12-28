//! The focused control on Windows, with UI Automation: reads it and writes into that
//! same one. Windows has one focus, in the front window, so that's the only app it can read.

use crate::FocusedField;
use anyhow::{Context, Result, anyhow, bail};
use std::time::Duration;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationValuePattern, UIA_DocumentControlTypeId,
    UIA_ValuePatternId,
};
use windows::core::{BSTR, Owned, PWSTR};

/// An app that doesn't answer when its field is read must not hang its caller.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Further from the desktop than any real page nests its controls.
const MAX_DEPTH: usize = 200;
/// The browser engines, by the framework UI Automation names. Other apps call their text areas
/// documents too, whose value is whatever text is in them, never an address.
const WEB_ENGINES: [&str; 2] = ["Chrome", "Gecko"];
/// How long a browser gets to build its page's accessibility tree.
const WAKE: Duration = Duration::from_secs(1);

/// Why [`fill`] wrote nothing.
#[derive(Debug)]
pub enum Refused<E> {
    /// The focused field couldn't be read.
    Unreadable(anyhow::Error),
    /// The app asked for isn't the one in front.
    NotFront(anyhow::Error),
    /// The caller's check turned the field down.
    Check(E),
    /// The field didn't take the text.
    TypeFailed(anyhow::Error),
}

/// Puts `text` into the focused control when `check` accepts it, and returns its app's name.
pub async fn fill<E: Send + 'static>(
    pid: Option<i64>,
    text: String,
    check: impl FnOnce(&FocusedField) -> Result<(), E> + Send + 'static,
) -> Result<String, Refused<E>> {
    let (writing, mut about_to_write) = tokio::sync::oneshot::channel::<()>();
    let work = tokio::task::spawn_blocking(move || {
        // Declared first, so it outlives every UI Automation object below.
        let _com = Com::enter().map_err(unreadable)?;
        let (field, control) = read_awake().map_err(unreadable)?;
        if pid.is_some() && pid != field.pid {
            return Err(Refused::NotFront(anyhow!(
                "That app isn't in front: the focused field is in {}. Bring its window to the front, click the field, and retry.",
                field.app
            )));
        }
        check(&field).map_err(Refused::Check)?;
        // Refused once the caller has given up: a late write would land after its hold on the computer.
        writing.send(()).map_err(|()| unreadable(too_slow()))?;
        set_value(&control, &text).map_err(Refused::TypeFailed)?;
        Ok(field.app)
    });
    if tokio::time::timeout(TIMEOUT, &mut about_to_write).await.is_err() {
        about_to_write.close();
        if about_to_write.try_recv().is_err() {
            return Err(unreadable(too_slow()));
        }
    }
    // A write under way is waited for, so it happens while this call still holds the computer.
    work.await.unwrap_or_else(|e| Err(unreadable(e.into())))
}

fn too_slow() -> anyhow::Error {
    anyhow!("the app didn't answer in time")
}

fn unreadable<E>(e: anyhow::Error) -> Refused<E> {
    Refused::Unreadable(e.context(
        "Can't read the focused field. Click it again and retry (a window running as administrator is out of reach)",
    ))
}

/// This thread's membership in COM's multithreaded apartment, left on drop.
struct Com;

impl Com {
    fn enter() -> Result<Self> {
        // SAFETY: no reserved pointer; a thread already in the apartment answers S_FALSE, which
        // counts as one more entry to leave.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: pairs the successful `CoInitializeEx` that made `self`, on the same thread.
        unsafe { CoUninitialize() }
    }
}

/// Replaces the control's text. The errors never quote it.
fn set_value(control: &IUIAutomationElement, text: &str) -> Result<()> {
    // SAFETY: a plain COM call on an element UI Automation returned.
    let value: IUIAutomationValuePattern = unsafe { control.GetCurrentPatternAs(UIA_ValuePatternId) }
        .map_err(|_| anyhow!("That field can't be filled in this way. Ask the user to type it."))?;
    // SAFETY: as above.
    unsafe { value.SetValue(&BSTR::from(text)) }
        .map_err(|_| anyhow!("Couldn't fill the field. Click it again and retry."))
}

/// Chromium builds its pages' accessibility tree only once something asks, so the first answer
/// shows no page: look again after a moment.
fn read_awake() -> Result<(FocusedField, IUIAutomationElement)> {
    let first = read()?;
    if !first.0.pages.is_empty() {
        return Ok(first);
    }
    std::thread::sleep(WAKE);
    read()
}

/// The focused control: its app, whether it's a password field, and the address of every web
/// page (a browser engine's UI Automation document) around it.
fn read() -> Result<(FocusedField, IUIAutomationElement)> {
    // SAFETY: COM is initialized on this thread (`Com`), and `CUIAutomation` implements `IUIAutomation`.
    let ui: IUIAutomation = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }?;
    // SAFETY: a plain COM call on an interface COM just created; the same holds for every call below.
    let focused = unsafe { ui.GetFocusedElement() }.context("nothing has the keyboard focus")?;
    // SAFETY: as above.
    let pid = u32::try_from(unsafe { focused.CurrentProcessId() }?)?;
    let mut field = FocusedField {
        app: app_name(pid)?,
        pid: Some(pid.into()),
        // SAFETY: as above.
        secure: unsafe { focused.CurrentIsPassword() }?.as_bool(),
        pages: Vec::new(),
    };
    // SAFETY: as above.
    let (walker, desktop) = unsafe { (ui.ControlViewWalker()?, ui.GetRootElement()?) };
    let mut element = focused.clone();
    for _ in 0..MAX_DEPTH {
        // SAFETY: as above.
        if unsafe { ui.CompareElements(&element, &desktop) }?.as_bool() {
            return Ok((field, focused));
        }
        // SAFETY: as above.
        if unsafe { element.CurrentControlType() }? == UIA_DocumentControlTypeId
            // SAFETY: as above.
            && WEB_ENGINES.contains(&unsafe { element.CurrentFrameworkId() }?.to_string().as_str())
        {
            // A browser's document holds its address as its value.
            // SAFETY: as above.
            let value: IUIAutomationValuePattern = unsafe { element.GetCurrentPatternAs(UIA_ValuePatternId) }
                // A missing pattern comes back as an error reading "completed successfully".
                .map_err(|_| anyhow!("the page doesn't say its address"))?;
            // SAFETY: as above.
            let page = unsafe { value.CurrentValue() }?.to_string();
            if page.is_empty() {
                bail!("the page doesn't say its address");
            }
            field.pages.push(page);
        }
        // SAFETY: as above.
        element = unsafe { walker.GetParentElement(&element) }?;
    }
    bail!("the focused field is nested too deep to check")
}

/// `C:\…\msedge.exe` → `msedge`: the program's own name, which no page or window title can set.
fn app_name(pid: u32) -> Result<String> {
    // SAFETY: asks only for query access; the handle is closed when `Owned` drops.
    let process = unsafe { Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?) };
    let mut path = [0u16; 1024];
    let mut len = u32::try_from(path.len())?;
    // SAFETY: `len` is the buffer's size going in and the path's length coming out.
    unsafe { QueryFullProcessImageNameW(*process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &raw mut len) }?;
    let path = String::from_utf16_lossy(&path[..usize::try_from(len)?]);
    std::path::Path::new(&path)
        .file_stem()
        .map(|name| name.to_string_lossy().into_owned())
        .context("the app has no program name")
}
