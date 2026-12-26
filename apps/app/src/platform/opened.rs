//! The files the system asks the app to open: a double click in the Finder, a drop on the Dock's
//! icon. macOS doesn't give them as arguments, but tells the app's delegate, at launch and later.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{ffi, sel, MainThreadMarker};
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSArray, NSURL};

/// Those the app didn't take yet
static FILES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// What is told of new ones, once the app draws
static CTX: OnceLock<egui::Context> = OnceLock::new();

type Method = extern "C-unwind" fn(&AnyObject, Sel, &NSApplication, &NSArray<NSURL>);

/// `application:openURLs:` of the app's delegate
extern "C-unwind" fn open_urls(
    _delegate: &AnyObject,
    _method: Sel,
    _app: &NSApplication,
    urls: &NSArray<NSURL>,
) {
    let paths = urls.iter().filter_map(|url| url.to_file_path());
    let mut files = FILES.lock().unwrap_or_else(PoisonError::into_inner);
    files.extend(paths);
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

/// Has the system tell the app of the files to open. After the event loop is made, and before it
/// runs: the files of the launch come first. The delegate is the event loop's own, which takes no
/// other one and doesn't open files: it is given the method that does.
pub fn listen() {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main);
    let Some(delegate) = app.delegate() else {
        return;
    };
    let object: &AnyObject = (*delegate).as_ref();
    let class: *const AnyClass = object.class();
    // SAFETY: a function of the signature AppKit calls this method with, an object and its selector
    // then two objects, which returns nothing, as its types tell. A method that is there already
    // isn't replaced.
    unsafe {
        let method = std::mem::transmute::<Method, Imp>(open_urls);
        let types = c"v@:@@".as_ptr();
        ffi::class_addMethod(class.cast_mut(), sel!(application:openURLs:), method, types);
    }
    // Once more, for the app to see what its delegate can do now
    app.setDelegate(None);
    app.setDelegate(Some(&delegate));
}

/// The files to open since the last time
pub fn take(ctx: &egui::Context) -> Vec<PathBuf> {
    CTX.get_or_init(|| ctx.clone());
    std::mem::take(&mut FILES.lock().unwrap_or_else(PoisonError::into_inner))
}
