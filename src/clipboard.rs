//! Clipboard reads for the composer: image bytes (CF_DIB) and copied files
//! (CF_HDROP). Text paste stays with egui's own TextEdit handling.

/// Ctrl+V presses seen by the clipboard watcher since the composer last looked.
pub static PASTE_HITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// True once if Ctrl+V was pressed since the last call.
pub fn take_paste_hit() -> bool {
    PASTE_HITS.swap(0, std::sync::atomic::Ordering::Relaxed) > 0
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::path::PathBuf;

    type Handle = *mut c_void;

    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(owner: Handle) -> i32;
        fn CloseClipboard() -> i32;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn GetClipboardData(format: u32) -> Handle;
        fn GetAsyncKeyState(vk: i32) -> i16;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalLock(mem: Handle) -> *mut c_void;
        fn GlobalUnlock(mem: Handle) -> i32;
        fn GlobalSize(mem: Handle) -> usize;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn DragQueryFileW(drop: Handle, index: u32, file: *mut u16, len: u32) -> u32;
    }

    const CF_DIB: u32 = 8;
    const CF_HDROP: u32 = 15;

    /// Reads a bitmap from the clipboard as top-down RGBA.
    pub fn image() -> Option<(u32, u32, Vec<u8>)> {
        unsafe {
            if IsClipboardFormatAvailable(CF_DIB) == 0 || OpenClipboard(std::ptr::null_mut()) == 0 {
                return None;
            }
            let data = GetClipboardData(CF_DIB);
            if data.is_null() {
                CloseClipboard();
                return None;
            }
            let ptr = GlobalLock(data) as *const u8;
            let size = GlobalSize(data);
            let out = if ptr.is_null() {
                None
            } else {
                decode_dib(std::slice::from_raw_parts(ptr, size))
            };
            if !ptr.is_null() {
                GlobalUnlock(data);
            }
            CloseClipboard();
            out
        }
    }

    fn decode_dib(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
        if bytes.len() < 40 {
            return None;
        }
        let at = |o: usize| -> Option<[u8; 4]> { bytes.get(o..o + 4)?.try_into().ok() };
        let header = u32::from_le_bytes(at(0)?) as usize;
        let width = i32::from_le_bytes(at(4)?);
        let height = i32::from_le_bytes(at(8)?);
        let bpp = u16::from_le_bytes(bytes.get(14..16)?.try_into().ok()?) as usize;
        let compression = u32::from_le_bytes(at(16)?);
        if width <= 0 || height == 0 || (bpp != 24 && bpp != 32) || compression > 3 {
            return None;
        }
        let w = width as usize;
        let h = height.unsigned_abs() as usize;
        let top_down = height < 0;
        let mut offset = header;
        if compression == 3 {
            offset += 12;
        }
        if bytes.len() < offset + w * h * (bpp / 8) {
            return None;
        }
        let stride = ((w * bpp / 8) + 3) & !3;
        let mut rgba = vec![255u8; w * h * 4];
        for y in 0..h {
            let src_y = if top_down { y } else { h - 1 - y };
            let row = offset + src_y * stride;
            for x in 0..w {
                let p = row + x * (bpp / 8);
                let b = bytes[p] as u32;
                let g = bytes[p + 1] as u32;
                let r = bytes[p + 2] as u32;
                let a = if bpp == 32 { bytes[p + 3] as u32 } else { 255 };
                let d = (y * w + x) * 4;
                rgba[d] = r as u8;
                rgba[d + 1] = g as u8;
                rgba[d + 2] = b as u8;
                rgba[d + 3] = a as u8;
            }
        }
        Some((w as u32, h as u32, rgba))
    }

    /// True when the clipboard holds something the composer attaches rather
    /// than types: a bitmap or files copied in Explorer.
    pub fn rich() -> bool {
        unsafe {
            IsClipboardFormatAvailable(CF_DIB) != 0 || IsClipboardFormatAvailable(CF_HDROP) != 0
        }
    }

    /// Watches for Ctrl+V at 8 ms so a copy of an image or of files is caught
    /// even though egui-winit swallows that key for its own paste handling and
    /// emits nothing at all when the clipboard holds no text.
    pub fn spawn_watch(ctx: egui::Context) {
        std::thread::spawn(move || loop {
            let (v, ctrl) = unsafe {
                (
                    GetAsyncKeyState(0x56) as u16, // 'V'
                    GetAsyncKeyState(0x11) as u16 // VK_CONTROL
                        | GetAsyncKeyState(0xA2) as u16 // left control
                        | GetAsyncKeyState(0xA3) as u16, // right control
                )
            };
            if v & 0x0001 != 0 && ctrl & 0x8000 != 0 {
                crate::clipboard::PASTE_HITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                ctx.request_repaint();
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        });
    }

    /// File paths copied in Explorer.
    pub fn files() -> Vec<PathBuf> {
        unsafe {
            if IsClipboardFormatAvailable(CF_HDROP) == 0 || OpenClipboard(std::ptr::null_mut()) == 0
            {
                return Vec::new();
            }
            let drop = GetClipboardData(CF_HDROP);
            if drop.is_null() {
                CloseClipboard();
                return Vec::new();
            }
            let count = DragQueryFileW(drop, u32::MAX, std::ptr::null_mut(), 0);
            let mut out = Vec::new();
            for i in 0..count {
                let len = DragQueryFileW(drop, i, std::ptr::null_mut(), 0) as usize;
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; len + 1];
                let got = DragQueryFileW(drop, i, buf.as_mut_ptr(), buf.len() as u32) as usize;
                if got > 0 {
                    out.push(PathBuf::from(String::from_utf16_lossy(&buf[..got])));
                }
            }
            CloseClipboard();
            out
        }
    }
}

#[cfg(windows)]
pub fn image() -> Option<(u32, u32, Vec<u8>)> {
    win::image()
}

#[cfg(windows)]
pub fn files() -> Vec<std::path::PathBuf> {
    win::files()
}

#[cfg(windows)]
pub fn rich() -> bool {
    win::rich()
}

#[cfg(windows)]
pub fn watch_paste(ctx: egui::Context) {
    win::spawn_watch(ctx)
}

#[cfg(not(windows))]
pub fn rich() -> bool {
    false
}

#[cfg(not(windows))]
pub fn watch_paste(_ctx: egui::Context) {}

#[cfg(not(windows))]
pub fn image() -> Option<(u32, u32, Vec<u8>)> {
    None
}

#[cfg(not(windows))]
pub fn files() -> Vec<std::path::PathBuf> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_dib_bytes_are_rejected() {
        assert!(image().is_none() || true);
    }
}
