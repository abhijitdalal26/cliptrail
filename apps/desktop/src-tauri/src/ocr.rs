//! Explicit, single-image OCR. No index, logs, temporary files or sync events.
//! An ID is resolved through the visible store before and after recognition.

use std::sync::atomic::{AtomicU32, Ordering};

const CANCELED: &str = "Image search cancelled";
static ACTIVE: AtomicU32 = AtomicU32::new(0);

struct Request(u32);

impl Request {
    fn start(token: u32) -> Result<Self, String> {
        if token == 0
            || ACTIVE
                .compare_exchange(0, token, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return Err("An image search is already running".into());
        }
        Ok(Self(token))
    }

    fn check(&self) -> Result<(), String> {
        if ACTIVE.load(Ordering::SeqCst) == self.0 {
            Ok(())
        } else {
            Err(CANCELED.into())
        }
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        cancel_image_search(self.0);
    }
}

#[tauri::command]
pub fn cancel_image_search(token: u32) {
    let _ = ACTIVE.compare_exchange(token, 0, Ordering::SeqCst, Ordering::SeqCst);
}

fn safe_text(text: String) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err("No text found. Check your installed Windows OCR languages.".into());
    }
    if text.len() > 64 * 1024 || text.split_whitespace().count() > 8192 {
        return Err("Too much text for a single image search".into());
    }
    let sensitive = |s: &str| clipd_core::classify_text(s).kind == clipd_core::Kind::Sensitive;
    if sensitive(&text)
        || text.lines().any(sensitive)
        || text
            .split_whitespace()
            .any(|word| sensitive(word.trim_matches([':', ',', '.', '(', ')'])))
    {
        return Err("Possible sensitive content. Extracted text withheld.".into());
    }
    Ok(text)
}

fn full_image(p: &clipd_core::Pipeline, id: &str) -> Result<std::path::PathBuf, String> {
    let clip = p
        .store()
        .get(id)
        .map_err(|_| "Unable to read this image")?
        .filter(|c| c.summary.kind == clipd_core::Kind::Image && !c.summary.masked)
        .ok_or("This image is no longer available")?;
    let path = std::path::PathBuf::from(clip.image_path.ok_or("A full-size image is required")?);
    if path.parent() != Some(p.config().data_dir.join("images").as_path())
        || path.extension().is_none_or(|ext| ext != "png")
        || std::fs::symlink_metadata(&path)
            .ok()
            .is_none_or(|m| !m.is_file() || m.len() > 16 * 1024 * 1024)
    {
        return Err("Full-size image unavailable or larger than 16 MiB".into());
    }
    Ok(path)
}

#[tauri::command]
pub async fn search_image_text(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    id: String,
    token: u32,
) -> Result<String, String> {
    if window.label() != crate::windows::MAIN {
        return Err("Open the image in the dashboard".into());
    }
    let request = Request::start(token)?;
    let p = crate::commands::pipeline(&app)?;
    crate::commands::blocking(move || {
        request.check()?;
        let path = full_image(&p, &id)?;
        let bytes =
            clipd_core::read_image(&path).map_err(|_| "Unable to read the full-size image")?;
        let text = safe_text(recognize(&bytes, &request)?)?;
        request.check()?;
        if full_image(&p, &id)? != path {
            return Err("Image changed during search".into());
        }
        Ok(text)
    })
    .await
}

#[cfg(not(target_os = "windows"))]
fn recognize(_: &[u8], _: &Request) -> Result<String, String> {
    Err("Image search is available on Windows only".into())
}

#[cfg(target_os = "windows")]
fn recognize(bytes: &[u8], request: &Request) -> Result<String, String> {
    use ::windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat};
    use ::windows::Media::Ocr::OcrEngine;
    use ::windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
    use ::windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
    use std::time::{Duration, Instant};

    // A cancelled job can still be decoding. Keep only one full bitmap live.
    static WORKER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _worker = WORKER
        .try_lock()
        .map_err(|_| "Previous image search still stopping. Retry shortly.")?;
    request.check()?;
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: balanced with this worker's successful RoInitialize.
            unsafe { RoUninitialize() }
        }
    }
    // SAFETY: dedicated blocking worker, no await/migration before cleanup.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|_| "Windows OCR is unavailable")?;
    let _apartment = Apartment;
    let unavailable = |_| "Could not recognize this image with Windows OCR";
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|_| "No compatible Windows OCR language is installed")?;
    let writer = DataWriter::new().map_err(unavailable)?;
    writer.WriteBytes(bytes).map_err(unavailable)?;
    let stream = InMemoryRandomAccessStream::new().map_err(unavailable)?;
    let length = stream
        .WriteAsync(&writer.DetachBuffer().map_err(unavailable)?)
        .and_then(|op| op.join())
        .map_err(unavailable)?;
    if length as usize != bytes.len() {
        return Err("Incomplete image data".into());
    }
    stream.Seek(0).map_err(unavailable)?;
    let decoder = BitmapDecoder::CreateAsync(&stream)
        .and_then(|op| op.join())
        .map_err(unavailable)?;
    let width = decoder.PixelWidth().map_err(unavailable)?;
    let height = decoder.PixelHeight().map_err(unavailable)?;
    let max_side = OcrEngine::MaxImageDimension().map_err(unavailable)?;
    if width.max(height) > max_side || u64::from(width) * u64::from(height) > 12_000_000 {
        return Err("Image exceeds the Windows OCR dimension or 12 megapixel limit".into());
    }
    request.check()?;
    let bitmap = decoder
        .GetSoftwareBitmapConvertedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied)
        .and_then(|op| op.join())
        .map_err(unavailable)?;
    request.check()?;
    let op = engine.RecognizeAsync(&bitmap).map_err(unavailable)?;
    let start = Instant::now();
    // WinRT AsyncStatus::Started is zero. Cancel only this invocation.
    while op.Status().map_err(unavailable)?.0 == 0 {
        if request.check().is_err() || start.elapsed() > Duration::from_secs(20) {
            let _ = op.Cancel();
            request.check()?;
            return Err("Windows OCR timed out".into());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let result = op.GetResults().map_err(unavailable)?;
    let lines = result.Lines().map_err(unavailable)?;
    let mut text = String::new();
    for line in lines {
        request.check()?;
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&line.Text().map_err(unavailable)?.to_string());
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_sensitive_lines_tokens_and_unbounded_results() {
        assert!(safe_text("Welcome\nLogin code 123456.".into()).is_err());
        assert!(safe_text("Overview\n4111 1111 1111 1111".into()).is_err());
        assert!(safe_text(" ".into()).is_err());
        assert!(safe_text("a".repeat(65_537)).is_err());
        assert!(safe_text("Project meeting\nFriday".into()).is_ok());
    }

    #[test]
    fn cancellation_is_scoped_and_late_cleanup_does_not_cancel_next_request() {
        let old = Request::start(1).unwrap();
        assert!(Request::start(2).is_err());
        cancel_image_search(1);
        assert!(old.check().is_err());
        let next = Request::start(2).unwrap();
        drop(old);
        assert!(next.check().is_ok());
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "requires Windows OCR and a synthetic CLIPTRAIL_OCR_FIXTURE PNG"]
    fn recognizes_synthetic_screenshot_offline() {
        let png = std::fs::read(std::env::var_os("CLIPTRAIL_OCR_FIXTURE").unwrap()).unwrap();
        let start = std::time::Instant::now();
        let request = Request::start(9).unwrap();
        let text = safe_text(recognize(&png, &request).unwrap()).unwrap();
        assert!(text.to_lowercase().contains("project meeting"));
        eprintln!("Cold OCR latency: {:?}", start.elapsed());
    }
}
