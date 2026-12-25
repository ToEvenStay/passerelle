//! Petites briques d'interface : textes, cases, piles, et actions écrites en Rust.

use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSButton, NSColor, NSControl, NSControlStateValueOff, NSControlStateValueOn, NSFont, NSFontWeightSemibold,
    NSImage, NSLayoutAttribute, NSMenuItem, NSStackView, NSTextField, NSUserInterfaceLayoutOrientation,
    NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSEdgeInsets, NSObject, NSString};
use std::ffi::c_void;

type Handler = Box<dyn Fn(&AnyObject)>;

define_class!(
    // SAFETY: NSObject accepte d'être héritée, et `Action` n'a pas de `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Handler]
    struct Action;

    impl Action {
        #[unsafe(method(fire:))]
        fn fire(&self, sender: &AnyObject) {
            // L'action peut remplacer la vue qui la porte : on se garde en vie jusqu'au bout.
            let kept = self.retain();
            (kept.ivars())(sender);
        }
    }
);

/// Lie une action à la vie de `owner`, qui ne garde pas sa cible tout seul.
fn attach(owner: &AnyObject, mtm: MainThreadMarker, handler: Handler) -> Retained<Action> {
    unsafe extern "C" {
        fn objc_setAssociatedObject(object: *const AnyObject, key: *const c_void, value: *const AnyObject, policy: usize);
    }
    static KEY: u8 = 0;
    const RETAIN: usize = 1;
    let blank: Allocated<Action> = Action::alloc(mtm);
    let blank = blank.set_ivars(handler);
    // SAFETY: initialiseur de NSObject, puis association retenue par `owner`.
    unsafe {
        let action: Retained<Action> = msg_send![super(blank), init];
        objc_setAssociatedObject(owner, (&raw const KEY).cast(), Retained::as_ptr(&action).cast(), RETAIN);
        action
    }
}

pub fn on<T: objc2::ClassType + Message + AsRef<NSControl>>(control: &T, handler: impl Fn(&T) + 'static) {
    let base: &NSControl = control.as_ref();
    let mtm = MainThreadMarker::from(base);
    let action = attach(
        base,
        mtm,
        Box::new(move |sender| {
            // SAFETY: seul `control` envoie cette action.
            handler(unsafe { &*(sender as *const AnyObject).cast::<T>() });
        }),
    );
    // SAFETY: `Action` implémente `fire:` et vit autant que le contrôle.
    unsafe {
        base.setTarget(Some(&action));
        base.setAction(Some(sel!(fire:)));
    }
}

pub fn menu_item(title: &str, mtm: MainThreadMarker, handler: impl Fn() + 'static) -> Retained<NSMenuItem> {
    let item = NSMenuItem::new(mtm);
    item.setTitle(&NSString::from_str(title));
    let action = attach(&item, mtm, Box::new(move |_| handler()));
    // SAFETY: comme ci-dessus.
    unsafe {
        item.setTarget(Some(&action));
        item.setAction(Some(sel!(fire:)));
    }
    item
}

pub fn rect(x: f64, y: f64, width: f64, height: f64) -> CGRect {
    CGRect::new(CGPoint::new(x, y), CGSize::new(width, height))
}

pub fn contains(r: &CGRect, p: CGPoint) -> bool {
    p.x >= r.origin.x
        && p.x < r.origin.x + r.size.width
        && p.y >= r.origin.y
        && p.y < r.origin.y + r.size.height
}

pub fn label(text: &str, size: f64, strong: bool, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    // SAFETY: constante exportée par AppKit.
    let weight = unsafe { NSFontWeightSemibold };
    let font =
        if strong { NSFont::systemFontOfSize_weight(size, weight) } else { NSFont::systemFontOfSize(size) };
    label.setFont(Some(&font));
    label
}

/// Explication sur plusieurs lignes, en gris.
pub fn note(text: &str, width: f64, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize(12.0)));
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    label.setSelectable(false);
    label.setPreferredMaxLayoutWidth(width);
    fix_width(&label, width);
    label
}

pub fn button(title: &str, mtm: MainThreadMarker, handler: impl Fn() + 'static) -> Retained<NSButton> {
    // SAFETY: bouton sans cible, `on` la pose ensuite.
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(&NSString::from_str(title), None, None, mtm)
    };
    on(&*button, move |_: &NSButton| handler());
    button
}

/// Bouton sans bord, avec un symbole de macOS.
pub fn symbol_button(
    symbol: &str,
    hint: &str,
    mtm: MainThreadMarker,
    handler: impl Fn() + 'static,
) -> Retained<NSButton> {
    let button = button("", mtm, handler);
    button.setImage(image(symbol, hint).as_deref());
    button.setBordered(false);
    button.setToolTip(Some(&NSString::from_str(hint)));
    button
}

pub fn image(symbol: &str, hint: &str) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(symbol),
        Some(&NSString::from_str(hint)),
    )
}

pub fn checkbox(
    title: &str,
    checked: bool,
    mtm: MainThreadMarker,
    handler: impl Fn(bool) + 'static,
) -> Retained<NSButton> {
    // SAFETY: case sans cible, `on` la pose ensuite.
    let button = unsafe {
        NSButton::checkboxWithTitle_target_action(&NSString::from_str(title), None, None, mtm)
    };
    button.setState(if checked { NSControlStateValueOn } else { NSControlStateValueOff });
    on(&*button, move |b: &NSButton| handler(b.state() == NSControlStateValueOn));
    button
}

pub fn stack(vertical: bool, spacing: f64, views: &[&NSView], mtm: MainThreadMarker) -> Retained<NSStackView> {
    let stack = NSStackView::stackViewWithViews(&NSArray::from_slice(views), mtm);
    stack.setSpacing(spacing);
    if vertical {
        stack.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        stack.setAlignment(NSLayoutAttribute::Leading);
    } else {
        stack.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
        stack.setAlignment(NSLayoutAttribute::CenterY);
    }
    stack
}

pub fn pad(stack: &NSStackView, margin: f64) {
    stack.setEdgeInsets(NSEdgeInsets { top: margin, left: margin, bottom: margin, right: margin });
}

/// Contenu d'un panneau : une largeur fixe, et un fond assez plein pour rester lisible.
/// Le verre de macOS 27 laisse sinon passer ce qu'il y a derrière.
pub fn sheet(stack: &NSStackView, width: f64) {
    pad(stack, 16.0);
    fix_width(stack, width + 32.0);
    stack.setWantsLayer(true);
    if let Some(layer) = stack.layer() {
        let color = NSColor::windowBackgroundColor().colorWithAlphaComponent(0.88);
        layer.setBackgroundColor(Some(&color.CGColor()));
    }
}

/// Espace élastique, pour pousser la suite à droite.
pub fn spacer(mtm: MainThreadMarker) -> Retained<NSView> {
    let view = NSView::new(mtm);
    view.setContentHuggingPriority_forOrientation(
        1.0,
        objc2_app_kit::NSLayoutConstraintOrientation::Horizontal,
    );
    view
}

pub fn fix_width(view: &NSView, width: f64) {
    view.widthAnchor().constraintEqualToConstant(width).setActive(true);
}

pub fn fix_height(view: &NSView, height: f64) {
    view.heightAnchor().constraintEqualToConstant(height).setActive(true);
}

/// Exécute sur le fil principal, après un délai.
pub fn later(seconds: f64, work: impl FnOnce() + 'static) {
    struct Local<T>(T);
    // SAFETY: créé et consommé sur le fil principal.
    unsafe impl<T> Send for Local<T> {}
    let _ = MainThreadMarker::new().expect("fil principal");
    let work = Local(work);
    let when = dispatch2::DispatchTime::try_from(std::time::Duration::from_secs_f64(seconds))
        .unwrap_or(dispatch2::DispatchTime::NOW);
    let _ = dispatch2::DispatchQueue::main().after(when, move || {
        let whole = work;
        (whole.0)();
    });
}

