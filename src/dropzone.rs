//! Drag and drop onto the window: links dragged from a browser, selected text with links,
//! internet shortcuts (.url) and text files of links. winit's own drop support only accepts
//! files, so it is turned off (main.rs) and this registers an OLE drop target instead.
//!
//! The drop target runs on the UI thread (OLE calls it from the message loop). It records what
//! happened in statics, and the app reads them each frame (`hovering`, `take_dropped`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static HOVER: AtomicBool = AtomicBool::new(false);
/// Links from the last drop; an empty list means something was dropped without any links.
static DROPPED: Mutex<Option<Vec<String>>> = Mutex::new(None);
static WAKE: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// True while something with links is dragged over the window.
/// How many links the drag over the window carries.
pub fn hover_count() -> usize {
    HOVER_COUNT.load(Ordering::Relaxed)
}

static HOVER_COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn hovering() -> bool {
    HOVER.load(Ordering::Relaxed)
}

/// The links of a drop that hasn't been handled yet.
pub fn take_dropped() -> Option<Vec<String>> {
    DROPPED.lock().unwrap().take()
}

fn wake() {
    if let Some(f) = WAKE.get() {
        f();
    }
}

/// The http(s)/ftp links in a piece of text, in order, without duplicates.
pub fn links_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for token in text.split(|c: char| c.is_whitespace() || c == '"' || c == '<' || c == '>') {
        // Brackets/quotes around a link, and the sentence's punctuation after it.
        let t = token
            .trim_start_matches(|c: char| matches!(c, '(' | '[' | '{' | '\'' | '`'))
            .trim_end_matches(|c: char| matches!(c, ')' | ']' | '}' | ',' | ';' | '\'' | '`' | '.' | '!' | '?' | ':'));
        let lower = t.to_ascii_lowercase();
        if (lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("ftp://"))
            && t.len() > 8
            && !out.iter().any(|l| l == t)
        {
            out.push(t.to_string());
        }
    }
    out
}

static CLIP_IGNORE: Mutex<String> = Mutex::new(String::new());
static CLIP_LAST: Mutex<String> = Mutex::new(String::new());

/// Text ByteRush itself puts on the clipboard (Copy link), which must not be offered back.
pub fn ignore_clipboard(text: &str) {
    *CLIP_IGNORE.lock().unwrap() = text.trim().to_string();
}

/// Whether a link points at a file worth offering (archives, programs, video, music, documents),
/// judged by its file name; plain web pages and images are not offered.
fn looks_like_download(url: &str) -> bool {
    use crate::model::Category;
    crate::util::filename_from_url(url)
        .map(|n| !matches!(Category::from_file_name(&n), Category::Other | Category::Images))
        .unwrap_or(false)
}

/// On every clipboard change (UI thread): with the watcher on and another app in front, offers
/// to download links to files with a Windows notification. The same text is offered once.
pub fn clipboard_changed(enabled: bool) {
    if !enabled || crate::win32::is_foreground() {
        return;
    }
    let Some(text) = crate::win32::clipboard_text() else { return };
    let text = text.trim().to_string();
    if text.is_empty() || text.len() > 64 * 1024 || *CLIP_IGNORE.lock().unwrap() == text {
        return;
    }
    {
        let mut last = CLIP_LAST.lock().unwrap();
        if *last == text {
            return;
        }
        *last = text.clone();
    }
    let links: Vec<String> = links_in(&text).into_iter().filter(|l| looks_like_download(l)).collect();
    if links.is_empty() {
        return;
    }
    let body = match links.as_slice() {
        [one] => crate::util::filename_from_url(one).unwrap_or_else(|| one.clone()),
        many => crate::i18n::trf("notif.clip_n", &[("n", &many.len())]),
    };
    crate::notify::show_offer(crate::i18n::tr("notif.clip_title").into(), body, crate::i18n::tr("notif.clip_button").into(), links.join("\n"));
}

/// Links from a dropped file: an internet shortcut's URL, or the links in a text file.
pub fn links_in_file(path: &std::path::Path) -> Vec<String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "url" => std::fs::read_to_string(path)
            .ok()
            .and_then(|s| s.lines().find_map(|l| l.trim().strip_prefix("URL=").map(|u| u.trim().to_string())))
            .map(|u| links_in(&u))
            .unwrap_or_default(),
        "txt" | "lst" => match std::fs::metadata(path) {
            Ok(m) if m.len() <= 1024 * 1024 => std::fs::read(path).map(|b| links_in(&String::from_utf8_lossy(&b))).unwrap_or_default(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use std::sync::atomic::AtomicU32;

    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);
    const IID_IUNKNOWN: Guid = Guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
    const IID_IDROPTARGET: Guid = Guid(0x0000_0122, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);

    fn same(a: &Guid, b: &Guid) -> bool {
        a.0 == b.0 && a.1 == b.1 && a.2 == b.2 && a.3 == b.3
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct PointL {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct FormatEtc {
        cf: u16,
        ptd: *mut c_void,
        aspect: u32,
        lindex: i32,
        tymed: u32,
    }

    #[repr(C)]
    struct StgMedium {
        tymed: u32,
        data: *mut c_void,
        release: *mut c_void,
    }

    const S_OK: i32 = 0;
    const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
    const CF_UNICODETEXT: u16 = 13;
    const CF_HDROP: u16 = 15;
    const TYMED_HGLOBAL: u32 = 1;
    const DVASPECT_CONTENT: u32 = 1;
    const DROPEFFECT_NONE: u32 = 0;
    const DROPEFFECT_COPY: u32 = 1;
    const DROPEFFECT_LINK: u32 = 4;

    #[link(name = "ole32")]
    extern "system" {
        fn RegisterDragDrop(hwnd: isize, target: *mut c_void) -> i32;
        fn ReleaseStgMedium(medium: *mut StgMedium);
    }
    #[link(name = "user32")]
    extern "system" {
        fn RegisterClipboardFormatW(name: *const u16) -> u32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalLock(h: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(h: *mut c_void) -> i32;
        fn GlobalSize(h: *mut c_void) -> usize;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn DragQueryFileW(hdrop: *mut c_void, index: u32, file: *mut u16, len: u32) -> u32;
    }

    /// Reads one format of the dragged data object as an HGLOBAL and hands its bytes to `f`.
    unsafe fn with_data<R>(obj: *mut c_void, cf: u16, f: impl FnOnce(*mut c_void, &[u8]) -> R) -> Option<R> {
        let vtbl = *(obj as *const *const usize);
        // IDataObject::GetData is method 3.
        let get_data: unsafe extern "system" fn(*mut c_void, *const FormatEtc, *mut StgMedium) -> i32 = std::mem::transmute(*vtbl.add(3));
        let fmt = FormatEtc { cf, ptd: std::ptr::null_mut(), aspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL };
        let mut medium = StgMedium { tymed: 0, data: std::ptr::null_mut(), release: std::ptr::null_mut() };
        if get_data(obj, &fmt, &mut medium) < 0 || medium.tymed != TYMED_HGLOBAL || medium.data.is_null() {
            return None;
        }
        let ptr = GlobalLock(medium.data) as *const u8;
        let result = if ptr.is_null() {
            None
        } else {
            let bytes = std::slice::from_raw_parts(ptr, GlobalSize(medium.data));
            let r = f(medium.data, bytes);
            GlobalUnlock(medium.data);
            Some(r)
        };
        ReleaseStgMedium(&mut medium);
        result
    }

    fn utf16(bytes: &[u8]) -> String {
        let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|u| *u != 0).collect();
        String::from_utf16_lossy(&units)
    }

    /// All links the dragged data offers: a browser link, links in text, or files with links.
    unsafe fn extract(obj: *mut c_void) -> Vec<String> {
        static URL_FORMAT: std::sync::OnceLock<u16> = std::sync::OnceLock::new();
        let url_cf = *URL_FORMAT.get_or_init(|| {
            let name: Vec<u16> = "UniformResourceLocatorW".encode_utf16().chain(Some(0)).collect();
            RegisterClipboardFormatW(name.as_ptr()) as u16
        });
        let mut links = Vec::new();
        if url_cf != 0 {
            if let Some(found) = with_data(obj, url_cf, |_, b| links_in(&utf16(b))) {
                links.extend(found);
            }
        }
        if links.is_empty() {
            if let Some(found) = with_data(obj, CF_UNICODETEXT, |_, b| links_in(&utf16(b))) {
                links.extend(found);
            }
        }
        if links.is_empty() {
            let files = with_data(obj, CF_HDROP, |h, _| {
                let n = DragQueryFileW(h, u32::MAX, std::ptr::null_mut(), 0);
                (0..n.min(200))
                    .map(|i| {
                        let len = DragQueryFileW(h, i, std::ptr::null_mut(), 0);
                        let mut buf = vec![0u16; len as usize + 1];
                        DragQueryFileW(h, i, buf.as_mut_ptr(), len + 1);
                        std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
            for f in files {
                for l in links_in_file(&f) {
                    if !links.contains(&l) {
                        links.push(l);
                    }
                }
            }
        }
        links
    }

    #[repr(C)]
    struct Target {
        vtbl: *const Vtbl,
        refs: AtomicU32,
        /// Whether the current drag has links (decides the cursor).
        accept: AtomicBool,
    }

    #[repr(C)]
    struct Vtbl {
        query_interface: unsafe extern "system" fn(*mut Target, *const Guid, *mut *mut c_void) -> i32,
        add_ref: unsafe extern "system" fn(*mut Target) -> u32,
        release: unsafe extern "system" fn(*mut Target) -> u32,
        drag_enter: unsafe extern "system" fn(*mut Target, *mut c_void, u32, PointL, *mut u32) -> i32,
        drag_over: unsafe extern "system" fn(*mut Target, u32, PointL, *mut u32) -> i32,
        drag_leave: unsafe extern "system" fn(*mut Target) -> i32,
        drop: unsafe extern "system" fn(*mut Target, *mut c_void, u32, PointL, *mut u32) -> i32,
    }

    fn effect(accept: bool, allowed: u32) -> u32 {
        if !accept {
            DROPEFFECT_NONE
        } else if allowed & DROPEFFECT_COPY != 0 {
            DROPEFFECT_COPY
        } else if allowed & DROPEFFECT_LINK != 0 {
            DROPEFFECT_LINK
        } else {
            DROPEFFECT_NONE
        }
    }

    unsafe extern "system" fn query_interface(this: *mut Target, iid: *const Guid, out: *mut *mut c_void) -> i32 {
        if same(&*iid, &IID_IUNKNOWN) || same(&*iid, &IID_IDROPTARGET) {
            add_ref(this);
            *out = this as *mut c_void;
            S_OK
        } else {
            *out = std::ptr::null_mut();
            E_NOINTERFACE
        }
    }
    unsafe extern "system" fn add_ref(this: *mut Target) -> u32 {
        (*this).refs.fetch_add(1, Ordering::Relaxed) + 1
    }
    // The target lives for the whole process, so it is never freed.
    unsafe extern "system" fn release(this: *mut Target) -> u32 {
        (*this).refs.fetch_sub(1, Ordering::Relaxed).saturating_sub(1).max(1)
    }
    unsafe extern "system" fn drag_enter(this: *mut Target, obj: *mut c_void, _keys: u32, _pt: PointL, eff: *mut u32) -> i32 {
        let links = extract(obj);
        HOVER_COUNT.store(links.len(), Ordering::Relaxed);
        let accept = !links.is_empty();
        (*this).accept.store(accept, Ordering::Relaxed);
        *eff = effect(accept, *eff);
        HOVER.store(accept, Ordering::Relaxed);
        wake();
        S_OK
    }
    unsafe extern "system" fn drag_over(this: *mut Target, _keys: u32, _pt: PointL, eff: *mut u32) -> i32 {
        *eff = effect((*this).accept.load(Ordering::Relaxed), *eff);
        S_OK
    }
    unsafe extern "system" fn drag_leave(_this: *mut Target) -> i32 {
        HOVER.store(false, Ordering::Relaxed);
        wake();
        S_OK
    }
    unsafe extern "system" fn drop(this: *mut Target, obj: *mut c_void, _keys: u32, _pt: PointL, eff: *mut u32) -> i32 {
        let links = extract(obj);
        *eff = effect(!links.is_empty(), *eff);
        (*this).accept.store(false, Ordering::Relaxed);
        HOVER.store(false, Ordering::Relaxed);
        *DROPPED.lock().unwrap() = Some(links);
        wake();
        S_OK
    }

    static VTBL: Vtbl = Vtbl { query_interface, add_ref, release, drag_enter, drag_over, drag_leave, drop };

    /// Registers the window as a drop target. Needs OLE initialised on this (the UI) thread
    /// and winit's own drop support turned off. `wake` asks for a redraw.
    pub fn register(hwnd: isize, wake_fn: impl Fn() + Send + Sync + 'static) -> bool {
        let _ = WAKE.set(Box::new(wake_fn));
        let target = Box::into_raw(Box::new(Target { vtbl: &VTBL, refs: AtomicU32::new(1), accept: AtomicBool::new(false) }));
        unsafe { RegisterDragDrop(hwnd, target as *mut c_void) >= 0 }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn register(_hwnd: isize, _wake: impl Fn() + Send + Sync + 'static) -> bool {
        false
    }
}

pub use imp::register;

#[cfg(test)]
mod tests {
    use super::links_in;

    #[test]
    fn finds_links_in_text() {
        let text = "Get it from https://example.com/a.zip, or (http://mirror.example.org/a.zip).\nftp://files.example.net/b.iso https://example.com/a.zip <https://x.example/c?d=1&e=2>";
        assert_eq!(
            links_in(text),
            vec![
                "https://example.com/a.zip",
                "http://mirror.example.org/a.zip",
                "ftp://files.example.net/b.iso",
                "https://x.example/c?d=1&e=2",
            ]
        );
        assert!(links_in("no links here, just www.example.com").is_empty());
    }
}
