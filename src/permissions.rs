//! Autorisations de macOS, demandées seulement pour les fonctions activées.

use crate::ax;
use objc2_app_kit::NSWorkspace;
use objc2_application_services::{AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt};
use objc2_core_foundation::{CFBoolean, CFDictionary};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::{NSBundle, NSString, NSURL};

pub fn accessibility() -> bool {
    ax::trusted()
}

pub fn screen() -> bool {
    CGPreflightScreenCaptureAccess()
}

/// Fait apparaître Passerelle dans la liste des Réglages, puis ouvre cette liste.
pub fn request_accessibility() {
    // SAFETY: la clé attend un booléen.
    unsafe {
        let options = CFDictionary::from_slices(&[kAXTrustedCheckOptionPrompt], &[CFBoolean::new(true)]);
        AXIsProcessTrustedWithOptions(Some(options.as_opaque()));
    }
    open_settings("Privacy_Accessibility");
}

pub fn request_screen() {
    CGRequestScreenCaptureAccess();
    open_settings("Privacy_ScreenCapture");
}

pub fn open_settings(pane: &str) {
    open(&format!("x-apple.systempreferences:com.apple.preference.security?{pane}"));
}

pub fn open(address: &str) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(address)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

/// macOS n'applique l'autorisation d'écran qu'au lancement suivant de l'app.
pub fn relaunch() {
    let path = NSBundle::mainBundle().bundlePath().to_string();
    let script = "while kill -0 \"$1\" 2>/dev/null; do sleep 0.1; done; open \"$0\"";
    let pid = std::process::id().to_string();
    let _ = std::process::Command::new("/bin/sh").args(["-c", script, &path, &pid]).spawn();
}
