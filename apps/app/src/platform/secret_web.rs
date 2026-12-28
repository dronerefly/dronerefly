//! What opens the user's servers, kept by the browser for the pages of this address alone, until the
//! user signs out.

fn storage() -> Result<web_sys::Storage, String> {
    let storage = web_sys::window().and_then(|window| window.local_storage().ok()?);
    storage.ok_or_else(|| "this browser keeps nothing for this page".to_owned())
}

/// The secret of this name. As on the desktop, where it also tells where it is.
pub fn load(name: &str) -> Result<Option<(String, ())>, String> {
    let kept = storage()?.get_item(name).ok().flatten();
    Ok(kept.map(|value| (value, ())))
}

pub fn save(name: &str, value: &str) -> Result<(), String> {
    let saved = storage()?.set_item(name, value);
    saved.map_err(|_| "this browser has no room left for this page".to_owned())
}

pub fn remove(name: &str) -> Result<(), String> {
    // It only fails where nothing can be kept
    let _ = storage()?.remove_item(name);
    Ok(())
}
