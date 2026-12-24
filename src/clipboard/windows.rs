use super::{MAX_BYTES, MAX_IMAGES, Paste, files};
use anyhow::{Context, Result, bail, ensure};
use flate2::{Compression, write::ZlibEncoder};
use std::{
    ffi::OsString, io::Write, mem::size_of, os::windows::ffi::OsStringExt, path::PathBuf,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::GlobalFree,
    Graphics::Gdi::*,
    System::{Console::GetConsoleWindow, DataExchange::*, Memory::*},
    UI::Shell::DragQueryFileW,
};

const CF_BITMAP: u32 = 2;
const UNICODE: u32 = 13;
const DROP: u32 = 15;
struct Open;
impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}
impl Open {
    fn acquire(owner: windows_sys::Win32::Foundation::HWND) -> Result<Self> {
        for _ in 0..5 {
            if unsafe { OpenClipboard(owner) } != 0 {
                return Ok(Self);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        bail!("Clipboard busy. Try again.")
    }
    fn has(&self, kind: u32) -> bool {
        kind != 0 && unsafe { IsClipboardFormatAvailable(kind) } != 0
    }
    fn bytes(&self, kind: u32) -> Result<Vec<u8>> {
        // Only registered PNG and CF_UNICODETEXT are HGLOBAL data. Copy the
        // bounded allocation before releasing the lock and the clipboard.
        unsafe {
            let handle = GetClipboardData(kind);
            ensure!(!handle.is_null(), "No clipboard data");
            let len = GlobalSize(handle);
            ensure!(
                (1..=MAX_BYTES).contains(&len),
                "Clipboard data is empty or exceeds 32 MiB"
            );
            let p = GlobalLock(handle);
            ensure!(!p.is_null(), "Cannot read clipboard data");
            let data = std::slice::from_raw_parts(p.cast::<u8>(), len).to_vec();
            GlobalUnlock(handle);
            Ok(data)
        }
    }
    fn paths(&self) -> Result<Vec<PathBuf>> {
        unsafe {
            let drop = GetClipboardData(DROP);
            ensure!(!drop.is_null(), "Cannot read file selection");
            let n = DragQueryFileW(drop, u32::MAX, null_mut(), 0);
            ensure!(n as usize <= MAX_IMAGES, "Select up to {MAX_IMAGES} files");
            let mut paths = Vec::new();
            for index in 0..n {
                let len = DragQueryFileW(drop, index, null_mut(), 0);
                ensure!((1..=32767).contains(&len), "Invalid clipboard path");
                let mut buf = vec![0; len as usize + 1];
                let copied = DragQueryFileW(drop, index, buf.as_mut_ptr(), len + 1);
                ensure!(copied == len, "Clipboard file selection changed");
                paths.push(PathBuf::from(OsString::from_wide(&buf[..len as usize])));
            }
            Ok(paths)
        }
    }
    fn bitmap(&self) -> Result<(u32, u32, Vec<u8>)> {
        // Ask GDI for tightly packed, top-down BGRX. The clipboard owns
        // HBITMAP; the screen DC is the only handle we need to release.
        unsafe {
            let handle = GetClipboardData(CF_BITMAP);
            let mut bmp = BITMAP::default();
            ensure!(
                !handle.is_null()
                    && GetObjectW(handle, size_of::<BITMAP>() as i32, (&raw mut bmp).cast()) != 0,
                "Cannot read clipboard bitmap"
            );
            let (w, h) = (bmp.bmWidth, bmp.bmHeight);
            ensure!(
                w > 0 && h > 0 && i64::from(w) * i64::from(h) <= 32_000_000,
                "Invalid bitmap or over 32 megapixels"
            );
            let mut pixels = vec![0u8; w as usize * h as usize * 4];
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = GetDC(null_mut());
            ensure!(!dc.is_null(), "Cannot convert clipboard bitmap");
            let rows = GetDIBits(
                dc,
                handle,
                0,
                h as u32,
                pixels.as_mut_ptr().cast(),
                &raw mut info,
                DIB_RGB_COLORS,
            );
            ReleaseDC(null_mut(), dc);
            ensure!(rows == h, "Incomplete clipboard bitmap");
            Ok((w as u32, h as u32, pixels))
        }
    }
}

fn unicode_text(text: &str) -> Vec<u16> {
    text.replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain([0])
        .collect()
}

pub fn write(text: &str) -> Result<()> {
    let data = unicode_text(text);
    ensure!(data.len() <= MAX_BYTES / 2, "Selection exceeds 32 MiB");
    // CF_UNICODETEXT needs a window owner, a movable allocation and a final NUL.
    unsafe {
        let window = GetConsoleWindow();
        ensure!(!window.is_null(), "No console window for clipboard");
        let _clip = Open::acquire(window)?;
        let handle = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(data.as_slice()));
        ensure!(!handle.is_null(), "Cannot allocate clipboard text");
        let ptr = GlobalLock(handle).cast::<u16>();
        if ptr.is_null() {
            GlobalFree(handle);
            bail!("Cannot prepare clipboard text")
        }
        ptr.copy_from_nonoverlapping(data.as_ptr(), data.len());
        GlobalUnlock(handle);
        if EmptyClipboard() == 0 || SetClipboardData(UNICODE, handle).is_null() {
            GlobalFree(handle);
            bail!("Cannot copy text")
        }
        // The system owns the allocation after a successful SetClipboardData.
    }
    Ok(())
}

#[test]
fn clipboard_text_is_nul_terminated_utf16_with_windows_line_breaks() {
    assert_eq!(
        unicode_text("é\n漢\r\n🌎"),
        "é\r\n漢\r\n🌎\0".encode_utf16().collect::<Vec<_>>()
    );
}

pub fn read() -> Result<Paste> {
    let clip = Open::acquire(null_mut())?;
    if clip.has(DROP) {
        let paths = clip.paths()?;
        drop(clip);
        return files(paths);
    }
    for name in ["PNG", "image/png"] {
        let format: Vec<_> = name.encode_utf16().chain([0]).collect();
        let kind = unsafe { RegisterClipboardFormatW(format.as_ptr()) };
        if clip.has(kind)
            && let Ok(data) = clip.bytes(kind)
            && data.starts_with(b"\x89PNG\r\n\x1a\n")
        {
            return Ok(Paste::Images(vec![data]));
        }
    }
    if clip.has(UNICODE) {
        let data = clip.bytes(UNICODE)?;
        let units = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u16::from_le_bytes(*p))
            .take_while(|c| *c != 0)
            .collect::<Vec<_>>();
        if !units.is_empty() {
            return Ok(Paste::Text(String::from_utf16_lossy(&units)));
        }
    }
    if clip.has(CF_BITMAP) {
        let (w, h, bgrx) = clip.bitmap()?;
        drop(clip);
        return Ok(Paste::Images(vec![png(w, h, &bgrx)?]));
    }
    bail!("Copy text or an image first")
}

// A single RGB PNG with unfiltered rows. The fourth byte returned by GDI is
// unused. Prefer the native PNG above when transparency is available.
fn png(w: u32, h: u32, bgrx: &[u8]) -> Result<Vec<u8>> {
    fn chunk(buf: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
        buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = buf.len();
        buf.extend_from_slice(tag);
        buf.extend_from_slice(data);
        buf.extend_from_slice(&crc32fast::hash(&buf[start..]).to_be_bytes());
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut info = w.to_be_bytes().to_vec();
    info.extend_from_slice(&h.to_be_bytes());
    info.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &info);
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    let mut row = Vec::with_capacity(w as usize * 3 + 1);
    for src in bgrx.chunks_exact(w as usize * 4) {
        row.clear();
        row.push(0);
        for p in src.as_chunks::<4>().0 {
            row.extend_from_slice(&[p[2], p[1], p[0]])
        }
        encoder.write_all(&row)?;
    }
    chunk(
        &mut out,
        b"IDAT",
        &encoder.finish().context("Could not encode screenshot")?,
    );
    chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

#[test]
fn bitmap_converts_to_top_down_rgb_png() {
    use std::io::Read;
    let data = png(1, 2, &[0, 0, 255, 0, 255, 0, 0, 0]).unwrap();
    let mut pixels = Vec::new();
    flate2::read::ZlibDecoder::new(&data[41..])
        .read_to_end(&mut pixels)
        .unwrap();
    assert_eq!(pixels, [0, 255, 0, 0, 0, 0, 0, 255]);
}
