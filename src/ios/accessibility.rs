//! Exposes GPUI's AccessKit tree to UIKit accessibility clients (VoiceOver,
//! XCUITest, Accessibility Inspector).
//!
//! `accesskit_ios::SubclassingAdapter` dynamically subclasses the GPUI Metal
//! view so it answers the UIAccessibility container methods from the tree.
//! The tree activates lazily, the first time a client asks for elements.

use accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate,
};
use accesskit_ios::SubclassingAdapter;
use std::ffi::c_void;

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

struct Deactivation(Box<dyn Fn() + Send>);

impl DeactivationHandler for Deactivation {
    fn deactivate_accessibility(&mut self) {
        (self.0)();
    }
}

/// Creates an adapter on `view`, which must be a live `UIView`; call on the
/// main thread.
pub(crate) unsafe fn create_adapter(
    view: *mut c_void,
    callbacks: gpui::A11yCallbacks,
) -> SubclassingAdapter {
    unsafe {
        SubclassingAdapter::new(
            view,
            Activation(callbacks.activation),
            Action(callbacks.action),
            Deactivation(callbacks.deactivation),
        )
    }
}

/// Applies `update` and raises the resulting UIAccessibility notifications.
pub(crate) fn update(adapter: &SubclassingAdapter, update: TreeUpdate) {
    if let Some(events) = adapter.update_if_active(|| update) {
        events.raise();
    }
}
