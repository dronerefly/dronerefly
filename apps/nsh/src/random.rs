//! Random bytes from the browser: NSH builds its packages for a source that the app gives.

use getrandom::Error;
use js_sys::Uint8Array;
use wasm_bindgen::prelude::*;

/// The most bytes the browser gives at once
const MOST: usize = 65536;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = crypto, js_name = getRandomValues, catch)]
    fn random_values(bytes: &Uint8Array) -> Result<JsValue, JsValue>;
}

/// The name and the form `getrandom` asks for
#[unsafe(no_mangle)]
unsafe extern "Rust" fn __getrandom_v03_custom(to: *mut u8, len: usize) -> Result<(), Error> {
    for at in (0..len).step_by(MOST) {
        let bytes = Uint8Array::new_with_length((len - at).min(MOST) as u32);
        random_values(&bytes).map_err(|_| Error::UNSUPPORTED)?;
        // SAFETY: `getrandom` gives `len` bytes to write, and these stay inside
        unsafe { bytes.raw_copy_to_ptr(to.add(at)) };
    }
    Ok(())
}
