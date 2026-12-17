use super::*;
fn render(data: &[u8], summary: bool) -> String {
    let r = parse_zip(data);
    if summary {
        r.summary_json()
    } else {
        r.full_json()
    }
}
/// Parse ZIP bytes from JavaScript. Set summary to false for full JSON.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(js_name=parseZip)]
pub fn parse_browser(data: &[u8], summary: bool) -> String {
    render(data, summary)
}
#[cfg(not(target_arch = "wasm32"))]
mod ffi {
    use super::*;
    use std::ffi::{CString, c_char};
    /// Parse a ZIP, returning an owned JSON string or null on ABI errors.
    /// # Safety
    /// data must point to len readable bytes for the duration of this call.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn elk_parse_zip(
        data: *const u8,
        len: usize,
        protocol: u32,
    ) -> *mut c_char {
        if data.is_null() || len > isize::MAX as usize || !matches!(protocol, 3 | 4) {
            return std::ptr::null_mut();
        }
        std::panic::catch_unwind(|| {
            // SAFETY: the caller owns the readable slice through return.
            let bytes = unsafe { std::slice::from_raw_parts(data, len) };
            CString::new(render(bytes, protocol == 3))
                .map(CString::into_raw)
                .unwrap_or_default()
        })
        .unwrap_or_default()
    }
    /// # Safety
    /// Pass null or an unmodified string returned by elk_parse_zip exactly once.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn elk_free(s: *mut c_char) {
        if !s.is_null() {
            unsafe { drop(CString::from_raw(s)) }
        }
    }
}
