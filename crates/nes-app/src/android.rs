//! Android-specific helpers: SAF (`content://`) ROM import.
//!
//! SDL3's Android file dialog returns `content://` URIs instead of filesystem
//! paths. The Java helper `NesActivity.copyContentToAppStorage` copies the
//! selected document into the app's persistent files directory and returns its
//! path, which the rest of the app can read with `std::fs` like any desktop
//! path.

use std::ffi::{CStr, CString};
use std::path::PathBuf;

use jni_sys::{JNIEnv, JavaVM, jclass, jint, jmethodID, jstring};

const ACTIVITY_CLASS: &str = "io/github/zhijuyingfeng/nesemulator/NesActivity";

unsafe extern "C" {
    fn SDL_GetAndroidJNIEnv() -> *mut std::ffi::c_void;
    /// SDL3's JNI entry point. It registers SDLActivity's native methods, but
    /// Rust's cdylib version script hides it from the dynamic symbol table, so
    /// `System.loadLibrary` does not call it. `NesActivity.loadLibraries`
    /// invokes it through `nativeInitSDLJNI` instead.
    #[link_name = "JNI_OnLoad"]
    fn sdl_jni_on_load(vm: *mut JavaVM, reserved: *mut std::ffi::c_void) -> jint;
}

/// Called from `NesActivity.loadLibraries()` right after the shared library is
/// loaded: forward to SDL3's `JNI_OnLoad` so SDLActivity's `native*` methods
/// (including `nativeGetVersion`, called right after loading) are registered.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_zhijuyingfeng_nesemulator_NesActivity_nativeInitSDLJNI(
    env: *mut JNIEnv,
    _class: jclass,
) {
    if env.is_null() {
        return;
    }
    unsafe {
        let fns = &(**env).v1_2;
        let mut vm: *mut JavaVM = std::ptr::null_mut();
        if (fns.GetJavaVM)(env, &mut vm) == 0 && !vm.is_null() {
            sdl_jni_on_load(vm, std::ptr::null_mut());
        }
    }
}

/// Return and clear a ROM URI the activity received from an `ACTION_VIEW`
/// intent (opening a `.nes` file from a file manager), if any.
pub fn take_pending_uri() -> Option<String> {
    call_string_method("takePendingUri", "()Ljava/lang/String;", None)
}

/// Copy a `content://` / `file://` URI into the app's persistent files
/// directory and return the local path.
pub fn copy_uri_to_app_storage(uri: &str) -> Option<PathBuf> {
    call_string_method(
        "copyContentToAppStorage",
        "(Ljava/lang/String;)Ljava/lang/String;",
        Some(uri),
    )
    .map(PathBuf::from)
}

fn call_string_method(
    method_name: &str,
    signature: &str,
    argument: Option<&str>,
) -> Option<String> {
    let env = unsafe { SDL_GetAndroidJNIEnv() } as *mut JNIEnv;
    if env.is_null() {
        return None;
    }
    unsafe {
        let fns = &(**env).v1_2;
        // This is called once per frame (pending-URI poll), so scope every
        // local reference to a frame; otherwise the native thread's local
        // reference table grows without bound.
        if (fns.PushLocalFrame)(env, 16) < 0 {
            let _ = (fns.ExceptionClear)(env);
            return None;
        }
        let result = (|| -> Option<String> {
            let class_name = CString::new(ACTIVITY_CLASS).ok()?;
            let class: jclass = (fns.FindClass)(env, class_name.as_ptr());
            if class.is_null() {
                let _ = (fns.ExceptionClear)(env);
                return None;
            }
            let method_name = CString::new(method_name).ok()?;
            let signature = CString::new(signature).ok()?;
            let method: jmethodID =
                (fns.GetStaticMethodID)(env, class, method_name.as_ptr(), signature.as_ptr());
            if method.is_null() {
                let _ = (fns.ExceptionClear)(env);
                return None;
            }
            let result = match argument {
                Some(value) => {
                    let value_c = CString::new(value).ok()?;
                    let jvalue: jstring = (fns.NewStringUTF)(env, value_c.as_ptr());
                    if jvalue.is_null() {
                        let _ = (fns.ExceptionClear)(env);
                        return None;
                    }
                    (fns.CallStaticObjectMethod)(env, class, method, jvalue)
                }
                None => (fns.CallStaticObjectMethod)(env, class, method),
            };
            if result.is_null() || (fns.ExceptionCheck)(env) {
                let _ = (fns.ExceptionClear)(env);
                return None;
            }
            let result = result as jstring;
            let chars = (fns.GetStringUTFChars)(env, result, std::ptr::null_mut());
            if chars.is_null() {
                let _ = (fns.ExceptionClear)(env);
                return None;
            }
            let path = CStr::from_ptr(chars).to_string_lossy().into_owned();
            (fns.ReleaseStringUTFChars)(env, result, chars);
            if path.is_empty() { None } else { Some(path) }
        })();
        (fns.PopLocalFrame)(env, std::ptr::null_mut());
        result
    }
}
