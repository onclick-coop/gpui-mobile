//! Exposes GPUI's AccessKit tree to UIKit accessibility clients (VoiceOver,
//! XCUITest, Accessibility Inspector).
//!
//! `accesskit_ios::SubclassingAdapter` dynamically subclasses the GPUI Metal
//! view so it answers the UIAccessibility container methods from the tree.
//! The tree activates lazily, the first time a client asks for elements.

use crate::a11y_bridge::{A11yAdapter, Handlers};
use accesskit::TreeUpdate;
use accesskit_ios::SubclassingAdapter;
use std::ffi::c_void;

/// Creates an adapter on `view`, which must be a live `UIView`; call on the
/// main thread.
pub(crate) unsafe fn create_adapter(view: *mut c_void, handlers: Handlers) -> SubclassingAdapter {
    unsafe {
        SubclassingAdapter::new(
            view,
            handlers.activation,
            handlers.action,
            handlers.deactivation,
        )
    }
}

impl A11yAdapter for SubclassingAdapter {
    /// Applies `update` and raises the resulting UIAccessibility notifications.
    fn update_if_active(&mut self, update: TreeUpdate) {
        if let Some(events) = SubclassingAdapter::update_if_active(self, || update) {
            events.raise();
        }
    }
}
