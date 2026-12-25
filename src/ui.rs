//! Petites briques d'interface : textes, cases, piles, et actions écrites en Rust.

use block2::RcBlock;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, Bool};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSBezierPath, NSBox, NSBoxType, NSButton, NSColor, NSControl, NSControlSize,
    NSControlStateValueOff, NSControlStateValueOn, NSFont, NSFontWeightSemibold, NSImage, NSLayoutAttribute,
    NSLayoutConstraintOrientation, NSLineCapStyle, NSLineJoinStyle, NSMenuItem, NSStackView, NSSwitch,
    NSTextField, NSTitlePosition, NSUserInterfaceLayoutOrientation, NSView,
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
        fn objc_setAssociatedObject(
            object: *const AnyObject,
            key: *const c_void,
            value: *const AnyObject,
            policy: usize,
        );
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
    let button =
        unsafe { NSButton::buttonWithTitle_target_action(&NSString::from_str(title), None, None, mtm) };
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

/// Une passerelle suspendue, en une couleur que macOS accorde à la barre.
pub fn emblem() -> Retained<NSImage> {
    let draw = RcBlock::new(|_: CGRect| {
        NSColor::blackColor().set();
        let at = CGPoint::new;
        let path = NSBezierPath::bezierPath();
        path.setLineWidth(1.5);
        path.setLineCapStyle(NSLineCapStyle::Round);
        path.setLineJoinStyle(NSLineJoinStyle::Round);
        // Le tablier, les deux pylônes, puis le câble d'une rive à l'autre.
        for (from, to) in
            [(at(1.0, 4.5), at(19.0, 4.5)), (at(5.5, 1.5), at(5.5, 13.5)), (at(14.5, 1.5), at(14.5, 13.5))]
        {
            path.moveToPoint(from);
            path.lineToPoint(to);
        }
        path.moveToPoint(at(1.0, 7.5));
        path.curveToPoint_controlPoint1_controlPoint2(at(5.5, 13.5), at(3.0, 8.5), at(4.5, 10.5));
        path.curveToPoint_controlPoint1_controlPoint2(at(14.5, 13.5), at(7.5, 5.8), at(12.5, 5.8));
        path.curveToPoint_controlPoint1_controlPoint2(at(19.0, 7.5), at(15.5, 10.5), at(17.0, 8.5));
        path.stroke();
        Bool::YES
    });
    let image = NSImage::imageWithSize_flipped_drawingHandler(CGSize::new(20.0, 15.0), false, &draw);
    image.setTemplate(true);
    image
}

/// Interrupteur, comme dans les réglages de macOS.
pub fn switch(
    name: &str,
    on: bool,
    mtm: MainThreadMarker,
    handler: impl Fn(bool) + 'static,
) -> Retained<NSSwitch> {
    let switch = NSSwitch::new(mtm);
    switch.setControlSize(NSControlSize::Small);
    switch.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
    NSAccessibility::setAccessibilityLabel(&*switch, Some(&NSString::from_str(name)));
    self::on(&*switch, move |s: &NSSwitch| handler(s.state() == NSControlStateValueOn));
    switch
}

pub fn menu_item(title: &str, mtm: MainThreadMarker, handler: impl Fn() + 'static) -> Retained<NSMenuItem> {
    let item = NSMenuItem::new(mtm);
    item.setTitle(&NSString::from_str(title));
    let action = attach(&item, mtm, Box::new(move |_| handler()));
    // SAFETY: `Action` implémente `fire:` et vit autant que l'élément.
    unsafe {
        item.setTarget(Some(&action));
        item.setAction(Some(sel!(fire:)));
    }
    item
}

/// Fond arrondi, dont la couleur suit l'apparence claire ou sombre.
pub fn card(radius: f64, color: &NSColor, mtm: MainThreadMarker) -> Retained<NSBox> {
    let card = NSBox::new(mtm);
    card.setBoxType(NSBoxType::Custom);
    card.setTitlePosition(NSTitlePosition::NoTitle);
    card.setBorderWidth(0.0);
    card.setCornerRadius(radius);
    card.setFillColor(color);
    card.setContentViewMargins(CGSize::new(0.0, 0.0));
    card
}

/// Lignes groupées sur un même fond, séparées par un trait.
pub fn section(rows: &[Retained<NSView>], width: f64, mtm: MainThreadMarker) -> Retained<NSView> {
    let mut parts: Vec<Retained<NSView>> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        if index > 0 {
            let line = NSBox::new(mtm);
            line.setBoxType(NSBoxType::Separator);
            fix_width(&line, width - 24.0);
            let line = stack(false, 0.0, &[&line], mtm);
            line.setEdgeInsets(NSEdgeInsets { top: 0.0, left: 12.0, bottom: 0.0, right: 12.0 });
            parts.push(Retained::into_super(line));
        }
        parts.push(row.clone());
    }
    let views: Vec<&NSView> = parts.iter().map(|p| &**p).collect();
    let list = stack(true, 0.0, &views, mtm);
    let card = card(10.0, &NSColor::quaternarySystemFillColor(), mtm);
    list.setTranslatesAutoresizingMaskIntoConstraints(false);
    card.addSubview(&list);
    list.topAnchor().constraintEqualToAnchor(&card.topAnchor()).setActive(true);
    list.leadingAnchor().constraintEqualToAnchor(&card.leadingAnchor()).setActive(true);
    card.bottomAnchor().constraintEqualToAnchor(&list.bottomAnchor()).setActive(true);
    fix_width(&card, width);
    Retained::into_super(card)
}

/// Une ligne de réglage : ce que c'est à gauche, de quoi le changer à droite.
pub fn row(
    picture: Option<&NSView>,
    title: &str,
    detail: Option<&str>,
    controls: &[&NSView],
    width: f64,
    mtm: MainThreadMarker,
) -> Retained<NSView> {
    let name = label(title, 13.0, false, mtm);
    let mut words: Vec<Retained<NSView>> = vec![Retained::into_super(Retained::into_super(name))];
    if let Some(detail) = detail {
        let taken: f64 = controls.iter().map(|c| c.fittingSize().width + 10.0).sum();
        let detail = note(detail, width - 24.0 - taken - 10.0, mtm);
        detail.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        words.push(Retained::into_super(Retained::into_super(detail)));
    }
    let views: Vec<&NSView> = words.iter().map(|w| &**w).collect();
    let words = stack(true, 2.0, &views, mtm);
    words.setHuggingPriority_forOrientation(999.0, NSLayoutConstraintOrientation::Vertical);
    let space = spacer(mtm);
    let mut parts: Vec<&NSView> = Vec::new();
    parts.extend(picture);
    parts.push(&words);
    parts.push(&space);
    parts.extend(controls);
    let row = stack(false, 10.0, &parts, mtm);
    row.setEdgeInsets(NSEdgeInsets { top: 7.0, left: 12.0, bottom: 7.0, right: 12.0 });
    fix_width(&row, width);
    row.heightAnchor().constraintGreaterThanOrEqualToConstant(36.0).setActive(true);
    // La pile centre ses éléments sans garantir la marge du plus haut.
    row.heightAnchor()
        .constraintGreaterThanOrEqualToAnchor_constant(&words.heightAnchor(), 16.0)
        .setActive(true);
    Retained::into_super(row)
}

pub fn stack(
    vertical: bool,
    spacing: f64,
    views: &[&NSView],
    mtm: MainThreadMarker,
) -> Retained<NSStackView> {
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
    view.setContentHuggingPriority_forOrientation(1.0, NSLayoutConstraintOrientation::Horizontal);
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
