//! Existing classic Outlook session only. Use the same apartment-scoped
//! IDispatch helpers as Word. Do not enumerate folders, mail or accounts.
use super::*;
use ::windows::core::IUnknown;
const OUTLOOK: GUID = GUID::from_u128(0x0006f03a_0000_0000_c000_000000000046);
pub(crate) fn owner() -> Option<u32> {
    let mut clients = crate::list_windows()
        .into_iter()
        .filter(|w| w.app_name.eq_ignore_ascii_case("outlook"))
        .map(|w| w.pid);
    let pid = clients.next()?;
    let exe = super::super::process_path(pid).to_ascii_lowercase();
    (clients.all(|p| p == pid)
        && (exe.ends_with(r"\microsoft office\root\office16\outlook.exe")
            || exe.ends_with(r"\microsoft office\office16\outlook.exe")))
    .then_some(pid)
}
fn clean(item: &Object) -> Option<()> {
    (item.number("Class")? == 43
        && !item.boolean("Sent")?
        && item.object("Recipients")?.number("Count")? == 0
        && item.object("Attachments")?.number("Count")? == 0
        && item.string("Subject")?.is_empty())
    .then_some(())
}
pub(crate) fn compose(pid: u32, text: &str, current: &dyn Fn() -> bool) -> Option<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
    }
    let _guard = Apartment;
    let mut running = None;
    unsafe {
        GetActiveObject(&OUTLOOK, None, &raw mut running).ok()?;
    }
    let app = Object(running?.cast().ok()?);
    if app.object("Inspectors")?.number("Count")? != 0 || owner() != Some(pid) || !current() {
        return None;
    }
    let result = app.call("CreateItem", DISPATCH_METHOD, &mut [0i32.into()], current)?;
    let item = Object(IDispatch::try_from(&result).ok()?);
    clean(&item)?;
    if !item.string("Body")?.is_empty() || owner() != Some(pid) {
        return None;
    }
    let value = text.replace('\n', "\r\n");
    item.call(
        "BodyFormat",
        DISPATCH_PROPERTYPUT,
        &mut [1i32.into()],
        current,
    )?;
    item.call(
        "Body",
        DISPATCH_PROPERTYPUT,
        &mut [value.as_str().into()],
        current,
    )?;
    clean(&item)?;
    if item.string("Body")? != value || !current() {
        return None;
    }
    item.call("Display", DISPATCH_METHOD, &mut [false.into()], current)?;
    if owner() != Some(pid) || app.object("Inspectors")?.number("Count")? != 1 {
        return None;
    }
    let inspector = app.call("ActiveInspector", DISPATCH_METHOD, &mut [], &|| true)?;
    let shown = Object(IDispatch::try_from(&inspector).ok()?).object("CurrentItem")?;
    if item.0.cast::<IUnknown>().ok()? != shown.0.cast::<IUnknown>().ok()? {
        return None;
    }
    clean(&shown)?;
    let after = shown.string("Body")?;
    (after == value || after == format!("{value}\r\n")).then_some(())
}
