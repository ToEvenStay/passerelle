//! Fonctions privées de macOS, cherchées à l'exécution : si l'une disparaît,
//! seule la fonctionnalité concernée est perdue.

use objc2_core_foundation::{
    CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize,
};
use objc2_core_graphics::{CGImage, CGWindowListCopyWindowInfo, CGWindowListOption};
use std::ffi::{CStr, c_void};
use std::ptr::NonNull;
use std::sync::OnceLock;

type Connection = unsafe extern "C" fn() -> i32;
type Capture = unsafe extern "C" fn(i32, *const u32, i32, u32) -> *mut CFArray;
type Responsible = unsafe extern "C" fn(i32) -> i32;
type Preflight = unsafe extern "C" fn(&CFString, *const c_void) -> i32;

const CAPTURE_BEST_RESOLUTION: u32 = 1 << 8;
const CAPTURE_WHOLE_WINDOW: u32 = 1 << 11;

pub const SKYLIGHT: &CStr = c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight";
const TCC: &CStr = c"/System/Library/PrivateFrameworks/TCC.framework/TCC";

/// Cherche un symbole dans une bibliothèque du système.
pub fn symbol(library: &CStr, name: &CStr) -> Option<NonNull<c_void>> {
    // SAFETY: bibliothèque du système, jamais refermée ; un symbole absent donne un pointeur nul.
    unsafe {
        let handle = libc::dlopen(library.as_ptr(), libc::RTLD_LAZY);
        let handle = if handle.is_null() { libc::RTLD_DEFAULT } else { handle };
        NonNull::new(libc::dlsym(handle, name.as_ptr()))
    }
}

/// Résout un symbole une seule fois, avec la signature annoncée.
#[macro_export]
macro_rules! private {
    ($library:expr, $name:literal as $kind:ty) => {{
        static FOUND: std::sync::OnceLock<Option<$kind>> = std::sync::OnceLock::new();
        // SAFETY: la signature est celle qu'emploient les outils existants pour ce symbole.
        *FOUND.get_or_init(|| {
            $crate::sky::symbol($library, $name)
                .map(|p| unsafe { std::mem::transmute::<*mut std::ffi::c_void, $kind>(p.as_ptr()) })
        })
    }};
}

/// Image d'une fenêtre, même réduite, recouverte par d'autres ou sur un autre bureau.
pub fn capture(window: u32) -> Option<CFRetained<CGImage>> {
    let connection = private!(SKYLIGHT, c"CGSMainConnectionID" as Connection)?;
    let capture = private!(SKYLIGHT, c"CGSHWCaptureWindowList" as Capture)?;
    // SAFETY: un seul identifiant, comme annoncé ; le tableau rendu nous appartient.
    let images = unsafe {
        let array = capture(connection(), &window, 1, CAPTURE_BEST_RESOLUTION | CAPTURE_WHOLE_WINDOW);
        CFRetained::cast_unchecked::<CFArray<CFType>>(CFRetained::from_raw(NonNull::new(array)?))
    };
    images.iter().next()?.downcast::<CGImage>().ok()
}

/// App au nom de laquelle un processus travaille : Safari pour son moteur web, par exemple.
pub fn responsible(pid: i32) -> i32 {
    match private!(SKYLIGHT, c"responsibility_get_pid_responsible_for_pid" as Responsible) {
        // SAFETY: un pid inexistant donne une valeur négative.
        Some(find) => match unsafe { find(pid) } {
            found if found > 0 => found,
            _ => pid,
        },
        None => pid,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Grant {
    Yes,
    No,
    /// Jamais demandée.
    Unasked,
}

/// Autorisation d'écouter le son des apps. macOS ne propose rien de public pour la lire.
pub fn audio_grant() -> Grant {
    let Some(preflight) = private!(TCC, c"TCCAccessPreflight" as Preflight) else { return Grant::Unasked };
    // SAFETY: lecture d'état, sans option.
    match unsafe { preflight(&CFString::from_static_str("kTCCServiceAudioCapture"), std::ptr::null()) } {
        0 => Grant::Yes,
        1 => Grant::No,
        _ => Grant::Unasked,
    }
}

/// Fenêtre à l'écran, telle que la décrit le serveur graphique. Origine en haut à gauche.
#[derive(Clone, Debug)]
pub struct Window {
    pub id: u32,
    pub pid: i32,
    pub layer: i64,
    pub owner: String,
    pub name: String,
    pub frame: CGRect,
    pub alpha: f64,
}

/// Fenêtres visibles, de la plus proche à la plus lointaine.
pub fn windows() -> Vec<Window> {
    let Some(list) = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly, 0) else {
        return Vec::new();
    };
    // SAFETY: tableau de dictionnaires aux clés chaînes, d'après la documentation.
    let list = unsafe { CFRetained::cast_unchecked::<CFArray<CFDictionary<CFString, CFType>>>(list) };
    list.iter().filter_map(|w| describe(&w)).collect()
}

fn describe(window: &CFDictionary<CFString, CFType>) -> Option<Window> {
    let number = |key: &'static str| {
        window.get(&CFString::from_static_str(key))?.downcast::<CFNumber>().ok()?.as_f64()
    };
    let text = |key: &'static str| {
        let value = window.get(&CFString::from_static_str(key))?;
        Some(value.downcast::<CFString>().ok()?.to_string())
    };
    let bounds =
        window.get(&CFString::from_static_str("kCGWindowBounds"))?.downcast::<CFDictionary>().ok()?;
    // SAFETY: ce dictionnaire a des clés chaînes et des nombres pour valeurs.
    let bounds = unsafe { CFRetained::cast_unchecked::<CFDictionary<CFString, CFType>>(bounds) };
    let side = |key: &'static str| {
        bounds.get(&CFString::from_static_str(key))?.downcast::<CFNumber>().ok()?.as_f64()
    };
    Some(Window {
        id: number("kCGWindowNumber")? as u32,
        pid: number("kCGWindowOwnerPID")? as i32,
        layer: number("kCGWindowLayer")? as i64,
        owner: text("kCGWindowOwnerName").unwrap_or_default(),
        name: text("kCGWindowName").unwrap_or_default(),
        frame: CGRect::new(
            CGPoint::new(side("X")?, side("Y")?),
            CGSize::new(side("Width")?, side("Height")?),
        ),
        alpha: number("kCGWindowAlpha").unwrap_or(1.0),
    })
}

/// Version de macOS, une fois pour toutes.
pub fn is_golden_gate() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| objc2::available!(macos = 27.0))
}
