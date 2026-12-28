//! Présence de Passerelle dans le Dock : absente par défaut, la barre des menus suffit.

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::{NSUserDefaults, ns_string};

pub fn enabled() -> bool {
    NSUserDefaults::standardUserDefaults().boolForKey(ns_string!("serversDock"))
}

pub fn toggle(mtm: MainThreadMarker) {
    NSUserDefaults::standardUserDefaults().setBool_forKey(!enabled(), ns_string!("serversDock"));
    apply(mtm);
}

pub fn apply(mtm: MainThreadMarker) {
    let policy = match enabled() {
        true => NSApplicationActivationPolicy::Regular,
        false => NSApplicationActivationPolicy::Accessory,
    };
    NSApplication::sharedApplication(mtm).setActivationPolicy(policy);
}

/// Sans la liste des serveurs, rien ne justifie une icône dans le Dock.
pub fn leave(mtm: MainThreadMarker) {
    NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
}
