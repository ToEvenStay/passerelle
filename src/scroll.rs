//! Sens du défilement : la souris dans un sens, le trackpad dans l'autre.
//!
//! macOS n'a qu'un réglage pour les deux. On intercepte donc les événements de
//! défilement, sur un fil à part pour ne jamais les retarder.

use crate::private;
use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy,
    CGEventType,
};
use std::ffi::{CStr, c_void};
use std::ptr::{NonNull, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicPtr, Ordering::Relaxed};

/// Ce que l'on change pour un type d'appareil.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Rule {
    pub vertical: bool,
    pub horizontal: bool,
    /// Lignes par cran de molette ; 0 laisse faire macOS.
    pub step: i64,
}

static MOUSE_VERTICAL: AtomicBool = AtomicBool::new(false);
static MOUSE_HORIZONTAL: AtomicBool = AtomicBool::new(false);
static PAD_VERTICAL: AtomicBool = AtomicBool::new(false);
static PAD_HORIZONTAL: AtomicBool = AtomicBool::new(false);
static STEP: AtomicI64 = AtomicI64::new(0);
static STARTED: AtomicBool = AtomicBool::new(false);
static TAP: AtomicPtr<CFMachPort> = AtomicPtr::new(null_mut());

pub fn set(mouse: Rule, pad: Rule) {
    MOUSE_VERTICAL.store(mouse.vertical, Relaxed);
    MOUSE_HORIZONTAL.store(mouse.horizontal, Relaxed);
    STEP.store(mouse.step, Relaxed);
    PAD_VERTICAL.store(pad.vertical, Relaxed);
    PAD_HORIZONTAL.store(pad.horizontal, Relaxed);
}

fn rule(continuous: bool) -> Rule {
    if continuous {
        Rule { vertical: PAD_VERTICAL.load(Relaxed), horizontal: PAD_HORIZONTAL.load(Relaxed), step: 0 }
    } else {
        Rule {
            vertical: MOUSE_VERTICAL.load(Relaxed),
            horizontal: MOUSE_HORIZONTAL.load(Relaxed),
            step: STEP.load(Relaxed),
        }
    }
}

/// Nouvelle valeur d'un axe. `fixed` : macOS recalcule lui-même les points d'après les lignes.
#[derive(Debug, PartialEq)]
struct Change {
    factor: i64,
    fixed: bool,
}

/// Un cran lent vaut une ligne : c'est lui qu'on agrandit. Au-delà, macOS a déjà accéléré.
fn change(lines: i64, reverse: bool, step: i64) -> Option<Change> {
    let sign = if reverse { -1 } else { 1 };
    if step > 0 && lines.abs() == 1 {
        return Some(Change { factor: sign * step, fixed: true });
    }
    reverse.then_some(Change { factor: sign, fixed: false })
}

pub fn running() -> bool {
    STARTED.load(Relaxed)
}

/// Commence l'écoute. Sans l'autorisation d'accessibilité, macOS refuse : on réessaiera.
pub fn start() {
    if STARTED.swap(true, Relaxed) {
        return;
    }
    std::thread::Builder::new()
        .name("defilement".into())
        .spawn(|| {
            if listen().is_none() {
                STARTED.store(false, Relaxed);
            }
        })
        .ok();
}

fn listen() -> Option<()> {
    // SAFETY: `on_scroll` a la signature attendue et n'utilise pas de données partagées.
    let tap: CFRetained<CFMachPort> = unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::TailAppendEventTap,
            CGEventTapOptions::Default,
            1 << CGEventType::ScrollWheel.0,
            Some(on_scroll),
            null_mut(),
        )?
    };
    let source = CFMachPort::new_run_loop_source(None, Some(&tap), 0)?;
    // SAFETY: constante exportée par CoreFoundation.
    CFRunLoop::current()?.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
    TAP.store(CFRetained::as_ptr(&tap).as_ptr(), Relaxed);
    CGEvent::tap_enable(&tap, true);
    CFRunLoop::run();
    // La boucle ne s'arrête que si macOS ferme l'écoute, par exemple l'autorisation retirée.
    TAP.store(null_mut(), Relaxed);
    None
}

unsafe extern "C-unwind" fn on_scroll(
    _: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    _: *mut c_void,
) -> *mut CGEvent {
    if kind == CGEventType::TapDisabledByTimeout || kind == CGEventType::TapDisabledByUserInput {
        // SAFETY: l'écoute vit aussi longtemps que la boucle qui nous appelle.
        if let Some(tap) = unsafe { TAP.load(Relaxed).as_ref() } {
            CGEvent::tap_enable(tap, true);
        }
    } else if kind == CGEventType::ScrollWheel {
        // SAFETY: macOS passe un événement valide pour la durée de l'appel.
        let event = unsafe { event.as_ref() };
        let continuous = integer(event, CGEventField::ScrollWheelEventIsContinuous) != 0;
        let (lines, points) = (integer(event, VERTICAL[0]), integer(event, VERTICAL[2]));
        if crate::wheel::takes(CGEvent::location(Some(event)), lines, points as f64, continuous) {
            return null_mut();
        }
        rewrite(event);
    }
    event.as_ptr()
}

const VERTICAL: [CGEventField; 3] = [
    CGEventField::ScrollWheelEventDeltaAxis1,
    CGEventField::ScrollWheelEventFixedPtDeltaAxis1,
    CGEventField::ScrollWheelEventPointDeltaAxis1,
];
const HORIZONTAL: [CGEventField; 3] = [
    CGEventField::ScrollWheelEventDeltaAxis2,
    CGEventField::ScrollWheelEventFixedPtDeltaAxis2,
    CGEventField::ScrollWheelEventPointDeltaAxis2,
];

fn integer(event: &CGEvent, field: CGEventField) -> i64 {
    CGEvent::integer_value_field(Some(event), field)
}

fn rewrite(event: &CGEvent) {
    // Un défilement fabriqué par une app a déjà le sens qu'elle voulait.
    if integer(event, CGEventField::EventSourceUnixProcessID) != 0 && !crate::app::trial("defilement") {
        return;
    }
    let rule = rule(integer(event, CGEventField::ScrollWheelEventIsContinuous) != 0);
    axis(event, VERTICAL, HID_SCROLL_Y, rule.vertical, rule.step);
    axis(event, HORIZONTAL, HID_SCROLL_X, rule.horizontal, rule.step);
}

fn axis(event: &CGEvent, fields: [CGEventField; 3], hid: u32, reverse: bool, step: i64) {
    let [line, fixed, point] = fields;
    let lines = CGEvent::integer_value_field(Some(event), line);
    let fraction = CGEvent::double_value_field(Some(event), fixed);
    let points = CGEvent::integer_value_field(Some(event), point);
    let Some(change) = change(lines, reverse, step) else { return };
    // Les lignes d'abord : les écrire fait recalculer les deux autres par macOS.
    CGEvent::set_integer_value_field(Some(event), line, lines * change.factor);
    if !change.fixed {
        CGEvent::set_double_value_field(Some(event), fixed, fraction * change.factor as f64);
        CGEvent::set_integer_value_field(Some(event), point, points * change.factor);
        scale_hid(event, hid, change.factor as f64);
    }
}

const IOKIT: &CStr = c"/System/Library/Frameworks/IOKit.framework/IOKit";
const GRAPHICS: &CStr = c"/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics";
const HID_SCROLL_X: u32 = 6 << 16;
const HID_SCROLL_Y: u32 = (6 << 16) | 1;

type CopyHid = unsafe extern "C" fn(&CGEvent) -> *mut c_void;
type GetFloat = unsafe extern "C" fn(*mut c_void, u32) -> f64;
type SetFloat = unsafe extern "C" fn(*mut c_void, u32, f64);

/// Certaines apps lisent l'événement matériel d'origine, joint à celui de macOS.
fn scale_hid(event: &CGEvent, field: u32, factor: f64) {
    let (Some(copy), Some(get), Some(set)) = (
        private!(GRAPHICS, c"CGEventCopyIOHIDEvent" as CopyHid),
        private!(IOKIT, c"IOHIDEventGetFloatValue" as GetFloat),
        private!(IOKIT, c"IOHIDEventSetFloatValue" as SetFloat),
    ) else {
        return;
    };
    unsafe extern "C" {
        fn CFRelease(object: *const c_void);
    }
    // SAFETY: l'objet copié nous appartient jusqu'à `CFRelease`.
    unsafe {
        let hid = copy(event);
        if !hid.is_null() {
            set(hid, field, get(hid, field) * factor);
            CFRelease(hid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_scrolling_alone_by_default() {
        assert_eq!(change(1, false, 0), None);
        assert_eq!(change(4, false, 3), None);
    }

    #[test]
    fn reverses() {
        assert_eq!(change(4, true, 3), Some(Change { factor: -1, fixed: false }));
        assert_eq!(change(0, true, 0), Some(Change { factor: -1, fixed: false }));
    }

    #[test]
    fn enlarges_a_slow_notch() {
        assert_eq!(change(-1, false, 3), Some(Change { factor: 3, fixed: true }));
        assert_eq!(change(1, true, 3), Some(Change { factor: -3, fixed: true }));
    }

    #[test]
    fn rewrites_a_real_event() {
        let event = CGEvent::new(None).expect("événement");
        CGEvent::set_type(Some(&event), CGEventType::ScrollWheel);
        CGEvent::set_integer_value_field(Some(&event), VERTICAL[0], 5);
        CGEvent::set_integer_value_field(Some(&event), VERTICAL[2], 47);
        axis(&event, VERTICAL, HID_SCROLL_Y, true, 3);
        assert_eq!(CGEvent::integer_value_field(Some(&event), VERTICAL[0]), -5);
        assert_eq!(CGEvent::integer_value_field(Some(&event), VERTICAL[2]), -47);
    }
}
