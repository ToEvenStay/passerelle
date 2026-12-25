//! Volume du Mac à la molette, au-dessus de l'icône du son de macOS, comme sous Windows.

use crate::ax::Element;
use crate::icons;
use crate::ui::{self, later};
use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSPanel, NSScreen, NSStatusWindowLevel, NSTextAlignment,
    NSTextField, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGDisplayBounds, CGError, CGGetDisplaysWithPoint};
use objc2_foundation::{NSString, NSUserDefaults, ns_string};
use std::cell::{Cell, OnceCell};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Points de volume par cran, comme Windows.
const NOTCH: f64 = 2.0;
/// Un cran très accéléré reste maîtrisable.
const FASTEST: i64 = 4;
/// Déplacement du doigt sur le trackpad pour un point de volume.
const SWIPE: f64 = 8.0;
const BAR: f64 = 40.0;

static ON: AtomicBool = AtomicBool::new(false);
static NATURAL: AtomicBool = AtomicBool::new(true);
/// Bords gauche et droit de l'icône, comptés depuis le bord droit de l'écran.
static SPAN: Mutex<Option<(f64, f64)>> = Mutex::new(None);
static REST: Mutex<f64> = Mutex::new(0.0);

pub fn set(on: bool) {
    ON.store(on, Relaxed);
}

/// Le pointeur est dans la barre : on repère où se trouve l'icône du son.
pub fn locate(mtm: MainThreadMarker) {
    if !ON.load(Relaxed) {
        return;
    }
    let pointer = NSEvent::mouseLocation();
    let near = NSScreen::screens(mtm).iter().map(|s| s.frame()).any(|f| {
        let top = f.origin.y + f.size.height;
        (f.origin.x..f.origin.x + f.size.width).contains(&pointer.x) && (top - BAR..=top).contains(&pointer.y)
    });
    if !near {
        return;
    }
    let store = NSUserDefaults::standardUserDefaults();
    let key = ns_string!("com.apple.swipescrolldirection");
    NATURAL.store(store.objectForKey(key).is_none() || store.boolForKey(key), Relaxed);
    let Some(agent) = icons::pid_of("com.apple.MenuBarAgent") else { return };
    let queue = GlobalQueueIdentifier::QualityOfService(DispatchQoS::UserInitiated);
    DispatchQueue::global_queue(queue).exec_async(move || {
        let span = find(agent);
        *SPAN.lock().unwrap_or_else(|e| e.into_inner()) = span;
    });
}

fn find(agent: i32) -> Option<(f64, f64)> {
    let bar = Element::app(agent).element("AXExtrasMenuBar")?;
    let (start, size) = bar.elements("AXChildren").iter().find_map(|holder| {
        let mut items = holder.elements("AXChildren").into_iter();
        items.find(|i| i.text("AXIdentifier").as_deref() == Some("com.apple.menuextra.sound"))?.frame()
    })?;
    let edge = right_edge(start)?;
    // Un peu de marge : l'icône est petite.
    Some((edge - start.x + 4.0, edge - start.x - size.width - 4.0))
}

/// Bord droit de l'écran, si le point est dans sa barre des menus.
fn right_edge(point: CGPoint) -> Option<f64> {
    let (mut display, mut count) = (0u32, 0u32);
    // SAFETY: une seule place, annoncée comme telle.
    let status = unsafe { CGGetDisplaysWithPoint(point, 1, &mut display, &mut count) };
    if status != CGError::Success || count == 0 {
        return None;
    }
    let bounds = CGDisplayBounds(display);
    (point.y - bounds.origin.y < BAR).then_some(bounds.origin.x + bounds.size.width)
}

/// Appelé pour chaque défilement, avant toute inversion. `true` : l'événement nous revient.
pub fn takes(at: CGPoint, lines: i64, points: f64, continuous: bool) -> bool {
    if !ON.load(Relaxed) {
        return false;
    }
    let Some((left, right)) = *SPAN.lock().unwrap_or_else(|e| e.into_inner()) else { return false };
    if !right_edge(at).is_some_and(|edge| (right..left).contains(&(edge - at.x))) {
        return false;
    }
    let mut rest = REST.lock().unwrap_or_else(|e| e.into_inner());
    *rest += wanted(lines, points, continuous, NATURAL.load(Relaxed));
    let whole = rest.trunc();
    *rest -= whole;
    if whole != 0.0 {
        crate::sound::nudge(whole as i32);
    }
    true
}

/// Points de volume demandés. Vers le haut monte le son, quel que soit le réglage de macOS.
fn wanted(lines: i64, points: f64, continuous: bool, natural: bool) -> f64 {
    let amount = if continuous { points / SWIPE } else { lines.clamp(-FASTEST, FASTEST) as f64 * NOTCH };
    if natural { -amount } else { amount }
}

struct Bubble {
    panel: Retained<NSPanel>,
    text: Retained<NSTextField>,
}

thread_local! {
    static BUBBLE: OnceCell<Bubble> = const { OnceCell::new() };
    static SHOWN: Cell<u64> = const { Cell::new(0) };
}

const WIDTH: f64 = 64.0;
const HEIGHT: f64 = 26.0;

/// Montre le volume un instant, sous l'icône.
pub fn show(percent: i32) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let turn = SHOWN.get() + 1;
    SHOWN.set(turn);
    BUBBLE.with(|cell| {
        let bubble = cell.get_or_init(|| bubble(mtm));
        bubble.text.setStringValue(&NSString::from_str(&format!("{percent} %")));
        let pointer = NSEvent::mouseLocation();
        let screens = NSScreen::screens(mtm);
        let Some(screen) =
            screens.iter().find(|s| ui::contains(&s.frame(), CGPoint::new(pointer.x, pointer.y - 1.0)))
        else {
            return;
        };
        let visible = screen.visibleFrame();
        let end = visible.origin.x + visible.size.width - WIDTH - 4.0;
        let top = visible.origin.y + visible.size.height;
        bubble
            .panel
            .setFrameOrigin(CGPoint::new((pointer.x - WIDTH / 2.0).min(end).round(), top - HEIGHT - 6.0));
        bubble.panel.orderFrontRegardless();
    });
    later(1.0, move || {
        if SHOWN.get() == turn {
            BUBBLE.with(|cell| {
                if let Some(bubble) = cell.get() {
                    bubble.panel.orderOut(None);
                }
            });
        }
    });
}

fn bubble(mtm: MainThreadMarker) -> Bubble {
    // SAFETY: initialiseur désigné ; `BUBBLE` garde le panneau en vie.
    let panel = unsafe {
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            ui::rect(0.0, 0.0, WIDTH, HEIGHT),
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        panel.setReleasedWhenClosed(false);
        panel
    };
    panel.setLevel(NSStatusWindowLevel);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setIgnoresMouseEvents(true);
    panel.setHidesOnDeactivate(false);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    let back = ui::card(HEIGHT / 2.0, &NSColor::windowBackgroundColor(), mtm);
    back.setFrame(ui::rect(0.0, 0.0, WIDTH, HEIGHT));
    let text = ui::label("", 13.0, true, mtm);
    text.setAlignment(NSTextAlignment::Center);
    text.setFrame(ui::rect(0.0, 4.0, WIDTH, 17.0));
    back.addSubview(&text);
    panel.setContentView(Some(&back));
    Bubble { panel, text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_is_louder_whatever_macos_does() {
        assert_eq!(wanted(1, 0.0, false, false), 2.0);
        assert_eq!(wanted(-1, 0.0, false, true), 2.0);
        assert_eq!(wanted(30, 0.0, false, false), 8.0);
    }

    #[test]
    fn follows_the_trackpad_slowly() {
        assert_eq!(wanted(0, -16.0, true, true), 2.0);
        assert_eq!(wanted(0, 4.0, true, false), 0.5);
    }
}
