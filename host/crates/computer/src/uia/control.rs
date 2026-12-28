//! Reads the focused control over UI Automation and writes into that same one. Windows has one focus, in the front
//! window, so that's the only app it can read.

use super::page::{self, Kind};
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
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationLegacyIAccessiblePattern,
    IUIAutomationValuePattern, UIA_ComboBoxControlTypeId, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
    UIA_LegacyIAccessiblePatternId, UIA_PATTERN_ID, UIA_ValuePatternId,
};
use windows::core::{BSTR, Interface, Owned, PWSTR};

/// An app that doesn't answer when its field is read must not hang its caller.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Further from the desktop than any real page nests its controls.
const MAX_DEPTH: usize = 200;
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

/// The focused control: its app, whether it's a password field, and the address of every web page around it.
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
    // SAFETY: as above.
    let is_desktop = |element: &IUIAutomationElement| unsafe { ui.CompareElements(element, &desktop) };
    let mut element = focused.clone();
    for _ in 0..MAX_DEPTH {
        if is_desktop(&element)?.as_bool() {
            return Ok((field, focused));
        }
        // SAFETY: as above.
        let parent = unsafe { walker.GetParentElement(&element) }?;
        // SAFETY: as above.
        let (kind, framework) = unsafe { (element.CurrentControlType()?, element.CurrentFrameworkId()?.to_string()) };
        let kind = if kind == UIA_DocumentControlTypeId {
            Kind::Document
        } else if [UIA_EditControlTypeId, UIA_ComboBoxControlTypeId].contains(&kind) {
            Kind::Field
        } else if is_desktop(&parent)?.as_bool() {
            Kind::Window
        } else {
            Kind::Other
        };
        field.pages.extend(page::address(&framework, kind, || value(&element))?);
        element = parent;
    }
    bail!("the focused field is nested too deep to check")
}

/// What a control says as its value, empty when it has none. A browser's page says its address.
fn value(control: &IUIAutomationElement) -> Result<String> {
    if let Some(value) = pattern::<IUIAutomationValuePattern>(control, UIA_ValuePatternId)? {
        // SAFETY: a plain COM call on an interface UI Automation returned.
        return Ok(unsafe { value.CurrentValue() }?.to_string());
    }
    // Windows itself shows a Firefox that doesn't speak UI Automation, with the values of its older interface here.
    let older = pattern::<IUIAutomationLegacyIAccessiblePattern>(control, UIA_LegacyIAccessiblePatternId)?;
    // SAFETY: as above.
    let value = older.map(|older| unsafe { older.CurrentValue() }).transpose()?;
    Ok(value.unwrap_or_default().to_string())
}

/// One of the ways to work with `control`, `None` when it doesn't have it.
fn pattern<T: Interface>(control: &IUIAutomationElement, id: UIA_PATTERN_ID) -> Result<Option<T>> {
    // SAFETY: a plain COM call on an element UI Automation returned.
    match unsafe { control.GetCurrentPatternAs(id) } {
        Ok(pattern) => Ok(Some(pattern)),
        // A missing one comes back as an error reading "completed successfully".
        Err(error) if error.code().is_ok() => Ok(None),
        Err(error) => Err(error.into()),
    }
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
