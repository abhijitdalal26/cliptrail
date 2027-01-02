//! Reading from and writing to the Win32 clipboard.
//!
//! Clip bodies are never logged; only format names and sizes at debug level.

use std::ffi::c_void;

use anyhow::{Context, Result, bail};
use clipd_core::{RawClip, RawContent};
use windows_sys::Win32::Foundation::{GetLastError, GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{
    EmptyClipboard, GetClipboardData, GetClipboardOwner, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use super::{
    CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT, OpenClipboardGuard, formats, owner_window,
    process_name_of_window,
};
use crate::{WriteContent, cfhtml, dib, dropfiles};

/// Only the watcher can use the foreground app as a hint for a known
/// helper. A later live read must not attribute an old copy to a new window.
fn source_app_now(watcher: bool) -> Option<String> {
    unsafe {
        let owner = process_name_of_window(GetClipboardOwner())?;
        if is_helper_process(&owner) {
            if !watcher {
                return None;
            }
            return process_name_of_window(GetForegroundWindow()).filter(|f| !is_helper_process(f));
        }
        Some(owner)
    }
}

/// Processes that own the clipboard on behalf of another app: WebView2
/// copies come from `msedgewebview2.exe` whatever app hosts it (Claude,
/// Teams, Outlook, new Notepad…), so the window in front says more.
fn is_helper_process(exe: &str) -> bool {
    exe.eq_ignore_ascii_case("msedgewebview2.exe")
}

pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Copy the bytes of a clipboard HGLOBAL.
unsafe fn global_bytes(handle: *mut c_void) -> Option<Vec<u8>> {
    if handle.is_null() {
        return None;
    }
    unsafe {
        let size = GlobalSize(handle);
        if size > 128 * 1024 * 1024 {
            return None;
        }
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(ptr as *const u8, size).to_vec();
        GlobalUnlock(handle);
        Some(bytes)
    }
}

/// Bytes of clipboard format `fmt`, if present. Clipboard must be open.
pub(super) fn format_bytes(fmt: u32) -> Option<Vec<u8>> {
    unsafe {
        if IsClipboardFormatAvailable(fmt) == 0 {
            return None;
        }
        global_bytes(GetClipboardData(fmt))
    }
}

fn format_dword(fmt: u32) -> Option<u32> {
    // The clipboard is open. Even a large allocation only needs a DWORD read.
    unsafe {
        let handle = GetClipboardData(fmt);
        if handle.is_null() || GlobalSize(handle) < size_of::<u32>() {
            return None;
        }
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            return None;
        }
        let value = ptr.cast::<u32>().read_unaligned();
        GlobalUnlock(handle);
        Some(u32::from_le(value))
    }
}

/// True if the content producer asked not to be recorded (password managers,
/// remote-desktop sync, Windows' own clipboard-history opt-out). Clipboard
/// must be open.
fn is_excluded() -> bool {
    let f = formats();
    producer_excludes(
        [f.exclude_from_monitor, f.viewer_ignore],
        [f.can_include_in_history, f.can_upload_to_cloud],
        |fmt| unsafe { IsClipboardFormatAvailable(fmt) != 0 },
        format_dword,
    )
}

fn producer_excludes(
    markers: [u32; 2],
    permissions: [u32; 2],
    available: impl Fn(u32) -> bool,
    read: impl Fn(u32) -> Option<u32>,
) -> bool {
    // Zero signals format registration failure. An advertised but unreadable
    // permission must never be mistaken for an absent one.
    markers.into_iter().any(|id| id == 0 || available(id))
        || permissions
            .into_iter()
            .any(|id| id == 0 || (available(id) && read(id) != Some(1)))
}

fn read_files() -> Option<Vec<String>> {
    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP) == 0 {
            return None;
        }
        let drop = GetClipboardData(CF_HDROP) as HDROP;
        if drop.is_null() {
            return None;
        }
        let count = DragQueryFileW(drop, u32::MAX, std::ptr::null_mut(), 0);
        let mut files = Vec::with_capacity(count as usize);
        for i in 0..count {
            let len = DragQueryFileW(drop, i, std::ptr::null_mut(), 0) as usize;
            if len == 0 {
                continue;
            }
            let mut buf = vec![0u16; len + 1];
            let got = DragQueryFileW(drop, i, buf.as_mut_ptr(), buf.len() as u32) as usize;
            files.push(String::from_utf16_lossy(&buf[..got.min(len)]));
        }
        (!files.is_empty()).then_some(files)
    }
}

fn read_text() -> Option<String> {
    let bytes = format_bytes(CF_UNICODETEXT)?;
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&u| u != 0)
        .collect();
    let text = String::from_utf16_lossy(&units);
    (!text.is_empty()).then_some(text)
}

fn read_html() -> Option<String> {
    cfhtml::parse(&format_bytes(formats().html)?)
}

fn read_image() -> Option<RawContent> {
    let f = formats();
    if let Some(png) = format_bytes(f.png) {
        let mut reader =
            image::ImageReader::with_format(std::io::Cursor::new(&png), image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(128 * 1024 * 1024);
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        reader.limits(limits);
        match reader.decode() {
            Ok(img) => {
                let rgba = img.into_rgba8();
                let (width, height) = rgba.dimensions();
                tracing::debug!(format = "PNG", width, height, "clipboard image");
                return Some(RawContent::Image {
                    width,
                    height,
                    rgba: rgba.into_raw(),
                });
            }
            Err(_) => tracing::debug!("PNG clipboard format undecodable"),
        }
    }
    for (fmt, name) in [(CF_DIBV5, "CF_DIBV5"), (CF_DIB, "CF_DIB")] {
        let Some(data) = format_bytes(fmt) else {
            continue;
        };
        match dib::dib_to_rgba(&data) {
            Ok((width, height, rgba)) => {
                tracing::debug!(format = name, width, height, "clipboard image");
                return Some(RawContent::Image {
                    width,
                    height,
                    rgba,
                });
            }
            Err(_) => tracing::debug!(format = name, "DIB undecodable"),
        }
    }
    None
}

/// Where a copied image came from: browsers' "Copy image" adds an HTML
/// flavor whose header names the page (`SourceURL`) and whose fragment is
/// the `<img>`. The page wins; the image's own address is the fallback.
fn read_image_source() -> Option<String> {
    let data = format_bytes(formats().html)?;
    cfhtml::source_url(&data).or_else(|| cfhtml::img_src(&cfhtml::parse(&data)?))
}

/// Read the clipboard content (priority: files, text(+html), image), plus
/// the web page an image came from when known.
/// The caller holds the clipboard lock.
fn read_content() -> Option<(RawContent, Option<String>)> {
    if is_excluded() {
        tracing::debug!("clipboard change excluded by producer opt-out format");
        return None;
    }
    if let Some(files) = read_files() {
        tracing::debug!(format = "CF_HDROP", count = files.len(), "clipboard files");
        return Some((RawContent::Files(files), None));
    }
    if let Some(text) = read_text() {
        let html = read_html();
        tracing::debug!(
            format = "CF_UNICODETEXT",
            chars = text.chars().count(),
            html_bytes = html.as_ref().map(String::len),
            "clipboard text"
        );
        return Some((RawContent::Text { text, html }, None));
    }
    read_image().map(|img| (img, read_image_source()))
}

fn sequence() -> Option<u32> {
    // The API also returns zero when the caller lacks clipboard access.
    std::num::NonZeroU32::new(unsafe { GetClipboardSequenceNumber() }).map(|n| n.get())
}

pub(super) fn read_snapshot(owner: HWND) -> Result<Option<(u32, Option<RawClip>)>> {
    let _open = OpenClipboardGuard::open(owner)?;
    // Delayed rendering can advance the counter even with the clipboard open.
    Ok(crate::snapshot::stable(sequence, || {
        let source_app = source_app_now(!owner.is_null());
        read_content().map(|(content, source_url)| RawClip {
            content,
            source_app,
            captured_at: now_ms(),
            source_url,
        })
    }))
}

/// See [`crate::read_current`].
pub fn read_current() -> Result<Option<RawClip>> {
    Ok(read_snapshot(std::ptr::null_mut())?.and_then(|(_, clip)| clip))
}

// ---- writing -------------------------------------------------------------

/// Hand `data` to the clipboard as format `fmt`. Clipboard must be open and
/// emptied. On success the system owns the memory.
pub(super) unsafe fn set_data(fmt: u32, data: &[u8]) -> Result<()> {
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1));
        if handle.is_null() {
            bail!("GlobalAlloc({} bytes) failed", data.len());
        }
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            GlobalFree(handle);
            bail!("GlobalLock failed");
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr as *mut u8, data.len());
        GlobalUnlock(handle);
        if SetClipboardData(fmt, handle).is_null() {
            let err = GetLastError();
            GlobalFree(handle);
            bail!("SetClipboardData(format {fmt}) failed (error {err})");
        }
        Ok(())
    }
}

fn utf16_nul_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

pub fn write_sensitive_text(text: &str) -> Result<()> {
    let f = formats();
    if [
        f.exclude_from_monitor,
        f.can_include_in_history,
        f.can_upload_to_cloud,
    ]
    .contains(&0)
    {
        bail!("Could not register privacy formats for private write");
    }
    let generation = {
        let _open = OpenClipboardGuard::open(owner_window()?)?;
        unsafe {
            if EmptyClipboard() == 0 {
                bail!("Could not clear clipboard before private write");
            }
            // Publish every opt-out before making the text available.
            set_data(f.exclude_from_monitor, &[1, 0, 0, 0])?;
            set_data(f.can_include_in_history, &[0; 4])?;
            set_data(f.can_upload_to_cloud, &[0; 4])?;
            set_data(CF_UNICODETEXT, &utf16_nul_bytes(text))?;
        }
        sequence()
    };
    if let Some(expected) = generation {
        let _ = std::thread::Builder::new()
            .name("private-clipboard".into())
            .spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(60));
                clear_private(expected);
            });
    }
    Ok(())
}

pub(super) fn clear_private(expected: u32) {
    let Ok(_open) = OpenClipboardGuard::open(std::ptr::null_mut()) else {
        return;
    };
    if sequence() == Some(expected) && is_excluded() {
        unsafe {
            EmptyClipboard();
        }
    }
}

/// See [`crate::write_clip`].
pub fn write_clip(content: WriteContent<'_>) -> Result<()> {
    let f = formats();
    // Build every payload before touching the clipboard.
    let mut items: Vec<(u32, Vec<u8>)> = Vec::new();
    match content {
        WriteContent::Text { text, html } => {
            items.push((CF_UNICODETEXT, utf16_nul_bytes(text)));
            if let Some(html) = html {
                let mut data = cfhtml::build(html);
                data.push(0);
                items.push((f.html, data));
            }
        }
        WriteContent::ImagePng(png) => {
            let img = image::load_from_memory_with_format(png, image::ImageFormat::Png)
                .context("decoding PNG")?
                .to_rgba8();
            let (w, h) = img.dimensions();
            items.push((f.png, png.to_vec()));
            items.push((CF_DIB, dib::rgba_to_dib32(w, h, img.as_raw())?));
        }
        WriteContent::Files(files) => {
            if files.is_empty() {
                bail!("no files to put on the clipboard");
            }
            items.push((CF_HDROP, dropfiles::encode(files)));
        }
    }

    let owner = owner_window()?;
    let _open = OpenClipboardGuard::open(owner)?;
    unsafe {
        if EmptyClipboard() == 0 {
            bail!("EmptyClipboard failed (error {})", GetLastError());
        }
        for (fmt, data) in &items {
            tracing::debug!(
                format = *fmt,
                bytes = data.len(),
                "writing clipboard format"
            );
            set_data(*fmt, data)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{is_helper_process, producer_excludes};

    #[test]
    fn property_capture_requires_every_advertised_permission() {
        let states = [None, Some(0), Some(1), Some(2), Some(u32::MAX)];
        for mask in 0u32..16 {
            for history in states {
                for cloud in states {
                    let blocked = producer_excludes(
                        [1, 2],
                        [3, 4],
                        |id| mask & (1 << (id - 1)) != 0,
                        |id| match id {
                            3 if mask & 4 != 0 => history,
                            4 if mask & 8 != 0 => cloud,
                            _ => panic!("must not read an absent flag or presence marker"),
                        },
                    );
                    let allowed = mask & 3 == 0
                        && (mask & 4 == 0 || history == Some(1))
                        && (mask & 8 == 0 || cloud == Some(1));
                    assert_eq!(blocked, !allowed);
                }
            }
        }
        for i in 0..4 {
            let mut ids = [1, 2, 3, 4];
            ids[i] = 0;
            assert!(producer_excludes(
                [ids[0], ids[1]],
                [ids[2], ids[3]],
                |_| false,
                |_| unreachable!()
            ));
        }
    }

    #[test]
    fn webview2_is_a_helper_and_real_apps_are_not() {
        assert!(is_helper_process("msedgewebview2.exe"));
        assert!(is_helper_process("MsEdgeWebView2.EXE"));
        assert!(!is_helper_process("msedge.exe"));
        assert!(!is_helper_process("chrome.exe"));
    }
}
