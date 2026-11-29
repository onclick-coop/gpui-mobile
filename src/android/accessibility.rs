//! Exposes GPUI's AccessKit tree to Android accessibility services.
//!
//! `accesskit_android::InjectingAdapter` installs an `AccessibilityDelegate` on
//! the activity's decor view, so TalkBack and `uiautomator` see the tree's
//! nodes as virtual views. GPUI builds node bounds in physical pixels relative
//! to the window, which matches the decor view's coordinate space.

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use accesskit_android::InjectingAdapter;
use jni_21::objects::JObject;
use jni_21::JavaVM;

struct Activation(Box<dyn Fn() -> Option<TreeUpdate> + Send>);

impl ActivationHandler for Activation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        (self.0)()
    }
}

struct Action(Box<dyn Fn(ActionRequest) + Send>);

impl ActionHandler for Action {
    fn do_action(&mut self, request: ActionRequest) {
        (self.0)(request);
    }
}

/// Creates an adapter on the current activity's decor view.
pub(crate) fn create_adapter(callbacks: gpui::A11yCallbacks) -> Result<InjectingAdapter, String> {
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
    let adapter = InjectingAdapter::new(
        &mut env,
        &decor_view,
        Activation(callbacks.activation),
        Action(callbacks.action),
    );
    Ok(adapter)
}
