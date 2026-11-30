//! Exposes GPUI's AccessKit tree to Android accessibility services.
//!
//! `accesskit_android::InjectingAdapter` installs an `AccessibilityDelegate` on
//! the activity's decor view, so TalkBack and `uiautomator` see the tree's
//! nodes as virtual views. GPUI builds node bounds in physical pixels relative
//! to the window, which matches the decor view's coordinate space.

use crate::a11y_bridge::{A11yAdapter, Handlers};
use accesskit::TreeUpdate;
use accesskit_android::InjectingAdapter;
use jni_21::objects::JObject;
use jni_21::JavaVM;

impl A11yAdapter for InjectingAdapter {
    fn update_if_active(&mut self, update: TreeUpdate) {
        InjectingAdapter::update_if_active(self, || update);
    }
}

/// Creates an adapter on the current activity's decor view.
pub(crate) fn create_adapter(handlers: Handlers) -> Result<InjectingAdapter, String> {
    let vm_ptr = super::jni::java_vm();
    let activity_ptr = super::jni::activity_as_ptr();
    if vm_ptr.is_null() || activity_ptr.is_null() {
        return Err("no JavaVM or activity".into());
    }
    // SAFETY: both pointers come from android-activity and stay valid for the
    // activity's lifetime; the activity pointer is a JNI global reference.
    let vm = unsafe { JavaVM::from_raw(vm_ptr.cast()) }.map_err(|e| e.to_string())?;
    // The adapter looks the env up again on every update, so the GPUI thread
    // must stay attached.
    let mut env = vm
        .attach_current_thread_permanently()
        .map_err(|e| e.to_string())?;
    let activity = unsafe { JObject::from_raw(activity_ptr.cast()) };
    let window = env
        .call_method(&activity, "getWindow", "()Landroid/view/Window;", &[])
        .and_then(|value| value.l())
        .map_err(|e| e.to_string())?;
    let decor_view = env
        .call_method(&window, "getDecorView", "()Landroid/view/View;", &[])
        .and_then(|value| value.l())
        .map_err(|e| e.to_string())?;
    // Deactivation has no Android counterpart: the delegate stays installed.
    drop(handlers.deactivation);
    let adapter =
        InjectingAdapter::new(&mut env, &decor_view, handlers.activation, handlers.action);
    Ok(adapter)
}
