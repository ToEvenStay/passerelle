//! La date et l'heure au centre de la barre des menus, sur chaque écran.
//!
//! macOS garde la sienne à droite : `icons` la lui fait retirer tant que celle-ci est là.

use crate::app::{self, App};
use crate::menus::{self, LEVEL};
use crate::{sky, ui};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityButtonRole, NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSBackingStoreType, NSColor, NSEvent, NSFont, NSPanel, NSScreen, NSTextAlignment, NSTextField, NSView,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{NSDate, NSDateFormatter, NSObjectProtocol, NSString};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const PADDING: f64 = 10.0;

define_class!(
    // SAFETY: NSView accepte d'être héritée, et `Face` n'a pas de `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    struct Face;

    unsafe impl NSObjectProtocol for Face {}

    impl Face {
        #[unsafe(method(mouseDown:))]
        fn pressed(&self, _: &NSEvent) {
            app::with(|app| app.toggle_calendar(self));
        }

        #[unsafe(method(rightMouseDown:))]
        fn pressed_right(&self, _: &NSEvent) {
            notifications();
        }

        /// Les mêmes gestes pour VoiceOver.
        #[unsafe(method(accessibilityPerformPress))]
        fn chosen(&self) -> bool {
            app::with(|app| app.toggle_calendar(self));
            true
        }

        #[unsafe(method(accessibilityPerformShowMenu))]
        fn chosen_menu(&self) -> bool {
            notifications();
            true
        }

        /// Le texte ne prend pas les clics à notre place.
        #[unsafe(method(hitTest:))]
        fn hit(&self, point: CGPoint) -> *mut NSView {
            let inside = ui::contains(&self.frame(), point);
            if inside { (&raw const **self).cast_mut() } else { std::ptr::null_mut() }
        }

        /// Le premier clic compte, même si une autre app a la main.
        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _: Option<&NSEvent>) -> bool {
            true
        }
    }
);

fn notifications() {
    app::with(|app| {
        app.close_popover();
        app.icons.notifications();
    });
}

struct Clock {
    panel: Retained<NSPanel>,
    face: Retained<Face>,
    text: Retained<NSTextField>,
    /// Couleur déduite du fond d'écran, et quand.
    guessed: Cell<Option<(bool, Instant)>>,
}

#[derive(Default)]
pub struct Center {
    clocks: RefCell<HashMap<u32, Clock>>,
    minute: Cell<i64>,
    now: RefCell<String>,
}

/// La date et l'heure, dans la langue et le format choisis dans macOS.
fn written() -> String {
    let now = NSDate::now();
    let part = |template: &str| {
        let format = NSDateFormatter::new();
        format.setLocalizedDateFormatFromTemplate(&NSString::from_str(template));
        format.stringFromDate(&now).to_string()
    };
    format!("{}  {}", part("EEEdMMM"), part("jmm"))
}

impl Center {
    /// À intervalles réguliers : suit l'heure, les écrans et les menus.
    pub fn update(&self, app: &App, appearance: Option<Retained<NSAppearance>>) {
        let minute = (NSDate::now().timeIntervalSince1970() / 60.0) as i64;
        if self.minute.replace(minute) != minute {
            self.now.replace(written());
        }
        let windows = sky::windows();
        let displays = menus::displays(app.mtm);
        let mut clocks = self.clocks.borrow_mut();
        clocks.retain(|number, clock| {
            let kept = displays.iter().any(|d| d.number == *number);
            if !kept {
                clock.panel.orderOut(None);
            }
            kept
        });
        for display in &displays {
            let clock = clocks.entry(display.number).or_insert_with(|| Clock::new(app.mtm));
            let Some(bar) = menus::bar(&windows, &display.flipped) else {
                clock.panel.orderOut(None);
                continue;
            };
            let guess = || clock.guess(display, bar.frame.size.height, &windows);
            clock.write(&self.now.borrow(), appearance.clone().or_else(guess).as_deref());
            let width = (clock.text.fittingSize().width + 2.0 * PADDING).ceil();
            let left = place(display.frame.size.width, width, notch(display.number, app.mtm));
            // Des menus très longs, une fois montrés, passent devant.
            if app.menus.shown_until(display.number) > left {
                clock.panel.orderOut(None);
                continue;
            }
            let height = bar.frame.size.height;
            let top = display.frame.origin.y + display.frame.size.height;
            let frame = ui::rect(display.frame.origin.x + left, top - height, width, height);
            if clock.panel.frame() != frame {
                clock.panel.setFrame_display(frame, true);
                let line = clock.text.fittingSize().height;
                clock.text.setFrame(ui::rect(0.0, ((height - line) / 2.0).round(), width, line));
            }
            // Comme macOS, plus discrète sur l'écran qui n'a pas la main.
            clock.panel.setAlphaValue(if display.active { 1.0 } else { 0.45 });
            if !clock.panel.isVisible() {
                clock.panel.orderFrontRegardless();
            }
        }
    }

    pub fn remove(&self) {
        self.clocks.borrow().values().for_each(|c| c.panel.orderOut(None));
    }
}

/// Bord gauche de l'encoche de cet écran, s'il en a une.
fn notch(number: u32, mtm: MainThreadMarker) -> Option<f64> {
    let screen = NSScreen::screens(mtm).iter().find(|s| menus::number(s) == Some(number))?;
    if screen.safeAreaInsets().top <= 0.0 {
        return None;
    }
    let area = screen.auxiliaryTopLeftArea();
    (area.size.width > 0.0).then_some(area.size.width)
}

/// Position depuis la gauche de l'écran : au centre, ou contre l'encoche qui l'occupe.
fn place(screen: f64, width: f64, notch: Option<f64>) -> f64 {
    match notch {
        Some(edge) => (edge - width).max(0.0).floor(),
        None => ((screen - width) / 2.0).round(),
    }
}

impl Clock {
    fn new(mtm: MainThreadMarker) -> Self {
        // SAFETY: initialiseur désigné ; `Clock` garde le panneau en vie.
        let panel = unsafe {
            let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
                NSPanel::alloc(mtm),
                ui::rect(0.0, 0.0, 10.0, 10.0),
                NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
                NSBackingStoreType::Buffered,
                false,
            );
            panel.setReleasedWhenClosed(false);
            panel
        };
        panel.setLevel(LEVEL);
        panel.setOpaque(false);
        // Un fond totalement transparent laisserait passer les clics entre les lettres.
        panel.setBackgroundColor(Some(&NSColor::colorWithWhite_alpha(0.5, 0.004)));
        panel.setHasShadow(false);
        panel.setHidesOnDeactivate(false);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::FullScreenNone,
        );
        // SAFETY: initialiseur hérité de NSView, sans variable à initialiser.
        let face: Retained<Face> =
            unsafe { msg_send![Face::alloc(mtm), initWithFrame: ui::rect(0.0, 0.0, 10.0, 10.0)] };
        face.setAccessibilityElement(true);
        // SAFETY: constante exportée par AppKit.
        face.setAccessibilityRole(Some(unsafe { NSAccessibilityButtonRole }));
        let text = ui::label("", 13.0, false, mtm);
        // SAFETY: constante exportée par AppKit.
        let weight = unsafe { objc2_app_kit::NSFontWeightMedium };
        text.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(13.0, weight)));
        text.setAlignment(NSTextAlignment::Center);
        text.setAccessibilityElement(false);
        face.addSubview(&text);
        panel.setContentView(Some(&face));
        Self { panel, face, text, guessed: Cell::default() }
    }

    /// Sans aucun de nos boutons dans la barre, on juge d'après le fond d'écran.
    fn guess(
        &self,
        display: &menus::Display,
        height: f64,
        windows: &[sky::Window],
    ) -> Option<Retained<NSAppearance>> {
        let known = self.guessed.get().filter(|(_, at)| at.elapsed() < Duration::from_secs(60));
        let dark = match known {
            Some((dark, _)) => dark,
            None => menus::dark(display, height, windows).unwrap_or(true),
        };
        if known.is_none() {
            self.guessed.set(Some((dark, Instant::now())));
        }
        // SAFETY: constantes exportées par AppKit.
        let name = unsafe { if dark { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } };
        NSAppearance::appearanceNamed(name)
    }

    fn write(&self, now: &str, appearance: Option<&NSAppearance>) {
        if self.text.stringValue().to_string() != now {
            let now = NSString::from_str(now);
            self.text.setStringValue(&now);
            self.face.setAccessibilityLabel(Some(&now));
        }
        // La barre est claire ou sombre selon le fond d'écran, pas selon le mode de macOS.
        if let Some(appearance) = appearance {
            objc2_app_kit::NSAppearanceCustomization::setAppearance(&**self.face, Some(appearance));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sits_in_the_middle() {
        assert_eq!(place(1920.0, 140.0, None), 890.0);
        assert_eq!(place(1440.0, 141.0, None), 650.0);
    }

    #[test]
    fn stays_clear_of_the_notch() {
        assert_eq!(place(1512.0, 140.0, Some(663.0)), 523.0);
    }
}
