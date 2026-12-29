//! Masque les menus de l'app active (Fichier, Édition…) et les rend au survol.
//!
//! macOS n'offre aucun moyen de retirer les menus d'une autre app. On pose donc par-dessus
//! une bande qui montre le fond d'écran. Elle laisse passer les clics et s'efface dès que
//! le pointeur arrive : les menus restent les vrais.

use crate::ax::Element;
use crate::sky::{self, Window};
use crate::ui::{contains, rect};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, msg_send};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSBackingStoreType, NSColor, NSPanel,
    NSRunningApplication, NSScreen, NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowStyleMask,
    NSWorkspace,
};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
    CGInterpolationQuality,
};
use objc2_foundation::{NSNumber, ns_string};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Juste au-dessus de la barre des menus (24), sous les menus ouverts (101).
pub const LEVEL: isize = 25;
const FADE: f64 = 0.12;
/// Un fond d'écran peut changer sans prévenir, selon l'heure par exemple.
const REPAINT: Duration = Duration::from_secs(300);

/// Étendue des menus d'une app, depuis le bord gauche de l'écran.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Span {
    /// Début du nom de l'app : la zone qui fait réapparaître les menus.
    name: f64,
    start: f64,
    end: f64,
}

/// `items` : position et largeur de chaque titre, dans l'ordre : pomme, nom de l'app, menus.
fn span(items: &[(f64, f64)]) -> Option<Span> {
    let (origin, _) = items.first()?;
    // La pomme est toujours à 10 points du bord, même sur l'autre écran.
    let left = origin - 10.0;
    let (name, _) = items.get(1)?;
    let (start, _) = items.get(2)?;
    let (last, width) = items.last()?;
    Some(Span { name: name - left, start: start - left + 2.0, end: last + width - left })
}

/// Ce qu'on vient de lire pour un écran : l'app dont il montre les menus, et leur étendue.
#[derive(Clone, Copy)]
struct Reading {
    display: u32,
    owner: Option<i32>,
    span: Option<Span>,
}

struct Cover {
    panel: Retained<NSPanel>,
    /// App dont les menus sont couverts.
    owner: Cell<Option<i32>>,
    span: Cell<Option<Span>>,
    painted: Cell<Option<(Span, Instant)>>,
    revealed: Cell<bool>,
}

#[derive(Default)]
pub struct Menus {
    covers: RefCell<HashMap<u32, Cover>>,
    /// Fin des menus de chaque écran, couverts ou non.
    ends: RefCell<HashMap<u32, f64>>,
    reading: Cell<bool>,
    again: Cell<bool>,
}

/// Écran, tel que le voient AppKit et le serveur graphique.
pub struct Display {
    pub number: u32,
    /// Origine en bas à gauche.
    pub frame: CGRect,
    /// Origine en haut à gauche.
    pub flipped: CGRect,
    pub active: bool,
}

/// Numéro d'un écran pour le serveur graphique.
pub fn number(screen: &NSScreen) -> Option<u32> {
    let number = screen.deviceDescription().objectForKey(ns_string!("NSScreenNumber"))?;
    Some(number.downcast_ref::<NSNumber>()?.as_u32())
}

pub fn displays(mtm: MainThreadMarker) -> Vec<Display> {
    let screens = NSScreen::screens(mtm);
    let Some(height) = screens.firstObject().map(|s| s.frame().size.height) else { return Vec::new() };
    let main = NSScreen::mainScreen(mtm).map(|s| s.frame());
    let one = |screen: Retained<NSScreen>| {
        let frame = screen.frame();
        Some(Display {
            number: number(&screen)?,
            frame,
            flipped: rect(
                frame.origin.x,
                height - frame.origin.y - frame.size.height,
                frame.size.width,
                frame.size.height,
            ),
            active: main == Some(frame),
        })
    };
    screens.iter().filter_map(one).collect()
}

/// App dont les menus s'affichent sur un écran qui n'a pas la main : celle de sa première fenêtre.
fn owner(windows: &[Window], display: &CGRect) -> Option<i32> {
    let middle =
        |w: &Window| CGPoint::new(w.frame.origin.x + w.frame.size.width / 2.0, w.frame.origin.y + 1.0);
    let real = |w: &&Window| w.layer == 0 && w.alpha > 0.0 && w.frame.size.height > 60.0;
    windows.iter().filter(real).find(|w| contains(display, middle(w))).map(|w| w.pid)
}

/// Barre des menus d'un écran, si elle est à l'écran.
pub fn bar<'a>(windows: &'a [Window], display: &CGRect) -> Option<&'a Window> {
    windows.iter().find(|w| {
        w.name == "Menubar"
            && w.layer == 24
            && (w.frame.origin.x - display.origin.x).abs() < 1.0
            && (w.frame.origin.y - display.origin.y).abs() < 1.0
    })
}

fn finder() -> Option<i32> {
    let found = NSRunningApplication::runningApplicationsWithBundleIdentifier(ns_string!("com.apple.finder"));
    found.firstObject().map(|a| a.processIdentifier())
}

fn queue() -> &'static DispatchQueue {
    static QUEUE: OnceLock<DispatchRetained<DispatchQueue>> = OnceLock::new();
    QUEUE.get_or_init(|| DispatchQueue::new("com.toevenstay.passerelle.menus", None))
}

impl Menus {
    /// Relit les menus à couvrir. Les apps répondent parfois lentement : on les interroge à part.
    pub fn update(&self, mtm: MainThreadMarker) {
        if self.reading.replace(true) {
            self.again.set(true);
            return;
        }
        let windows = sky::windows();
        let front = NSWorkspace::sharedWorkspace().menuBarOwningApplication().map(|a| a.processIdentifier());
        let wanted: Vec<(u32, Option<i32>)> = displays(mtm)
            .iter()
            .map(|d| {
                let shown = bar(&windows, &d.flipped).is_some();
                let pid = if d.active { front } else { owner(&windows, &d.flipped).or_else(finder) };
                (d.number, pid.filter(|_| shown))
            })
            .collect();
        queue().exec_async(move || {
            let read = |pid: i32| {
                let items = Element::app(pid).element("AXMenuBar")?.elements("AXChildren");
                let items: Vec<(f64, f64)> =
                    items.iter().filter_map(|i| i.frame()).map(|(p, s)| (p.x, s.width)).collect();
                span(&items)
            };
            let one =
                |(display, owner): (u32, Option<i32>)| Reading { display, owner, span: owner.and_then(read) };
            let readings: Vec<Reading> = wanted.into_iter().map(one).collect();
            DispatchQueue::main().exec_async(move || {
                crate::app::with(|app| {
                    app.menus.reading.set(false);
                    let ends = readings.iter().filter_map(|r| Some((r.display, r.span?.end)));
                    app.menus.ends.replace(ends.collect());
                    if crate::settings::Flag::HideMenus.get() {
                        app.menus.apply(&readings, app.mtm);
                    }
                    if app.menus.again.replace(false) {
                        app.menus.update(app.mtm);
                    }
                });
            });
        });
    }

    fn apply(&self, readings: &[Reading], mtm: MainThreadMarker) {
        let displays = displays(mtm);
        let windows = sky::windows();
        let mut covers = self.covers.borrow_mut();
        covers.retain(|number, cover| {
            let kept = displays.iter().any(|d| d.number == *number);
            if !kept {
                cover.panel.orderOut(None);
            }
            kept
        });
        for reading in readings {
            let Some(display) = displays.iter().find(|d| d.number == reading.display) else { continue };
            let cover = covers.entry(reading.display).or_insert_with(|| Cover::new(mtm));
            // Une app occupée ne répond plus, mais ses menus n'ont pas bougé : la bande reste.
            let same = reading.owner.is_some() && cover.owner.get() == reading.owner;
            let span = reading.span.or_else(|| cover.span.get().filter(|_| same));
            match (span, bar(&windows, &display.flipped)) {
                (Some(span), Some(bar)) => {
                    cover.owner.set(reading.owner);
                    cover.place(span, display, bar, &windows);
                }
                _ => cover.remove(),
            }
        }
        drop(covers);
        self.pointer(mtm);
    }

    /// Jusqu'où vont les menus visibles sur un écran, depuis son bord gauche.
    pub fn shown_until(&self, display: u32) -> f64 {
        let covers = self.covers.borrow();
        let covered = covers.get(&display).is_some_and(|c| c.span.get().is_some() && !c.revealed.get());
        if covered { 0.0 } else { self.ends.borrow().get(&display).copied().unwrap_or(0.0) }
    }

    pub fn remove(&self) {
        self.covers.borrow().values().for_each(Cover::remove);
    }

    /// L'écran, le bureau ou le fond d'écran a pu changer.
    pub fn repaint(&self) {
        self.covers.borrow().values().for_each(|c| c.painted.set(None));
    }

    /// Montre les menus sous le pointeur, ou tant que l'un d'eux est ouvert.
    pub fn pointer(&self, mtm: MainThreadMarker) {
        let covers = self.covers.borrow();
        if covers.is_empty() {
            return;
        }
        let pointer = objc2_app_kit::NSEvent::mouseLocation();
        for display in displays(mtm) {
            let Some(cover) = covers.get(&display.number) else { continue };
            let Some(span) = cover.span.get() else { continue };
            let height = cover.panel.frame().size.height;
            let top = display.frame.origin.y + display.frame.size.height;
            let zone =
                rect(display.frame.origin.x + span.name, top - height, span.end - span.name, height + 1.0);
            let open = || cover.revealed.get() && menu_open(&display.flipped, height);
            cover.reveal(contains(&zone, pointer) || open());
        }
    }
}

/// Un menu est déroulé juste sous la barre.
fn menu_open(display: &CGRect, height: f64) -> bool {
    sky::windows().iter().any(|w| {
        let under = w.frame.origin.y - display.origin.y;
        w.layer == 101 && (0.0..height + 8.0).contains(&under) && contains(display, w.frame.origin)
    })
}

impl Cover {
    fn new(mtm: MainThreadMarker) -> Self {
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            rect(0.0, 0.0, 10.0, 10.0),
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: `Cover` garde la fenêtre en vie.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setLevel(LEVEL);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        panel.setHidesOnDeactivate(false);
        // macOS la ferait grandir en apparaissant : les menus dépasseraient un instant.
        panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
        panel.setIgnoresMouseEvents(true);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::FullScreenNone,
        );
        if let Some(view) = panel.contentView() {
            view.setWantsLayer(true);
        }
        Self {
            panel,
            owner: Cell::default(),
            span: Cell::default(),
            painted: Cell::default(),
            revealed: Cell::default(),
        }
    }

    fn place(&self, span: Span, display: &Display, bar: &Window, windows: &[Window]) {
        let fresh = self.painted.get().is_some_and(|(s, at)| s == span && at.elapsed() < REPAINT);
        let height = bar.frame.size.height;
        self.span.set(Some(span));
        if !fresh {
            let Some(image) = background(span, bar, &display.flipped, windows) else {
                return self.remove();
            };
            let top = display.frame.origin.y + display.frame.size.height;
            let frame =
                rect(display.frame.origin.x + span.start, top - height, span.end - span.start, height);
            self.panel.setFrame_display(frame, true);
            if let Some(layer) = self.panel.contentView().and_then(|v| v.layer()) {
                // SAFETY: une image est un contenu accepté par un calque.
                unsafe {
                    let _: () = msg_send![&layer, setContents: &*CFRetained::as_ptr(&image).as_ptr().cast::<objc2::runtime::AnyObject>()];
                }
            }
            self.painted.set(Some((span, Instant::now())));
        }
        if !self.panel.isVisible() {
            self.panel.setAlphaValue(if self.revealed.get() { 0.0 } else { 1.0 });
            self.panel.orderFrontRegardless();
        }
    }

    fn remove(&self) {
        self.owner.set(None);
        self.span.set(None);
        self.painted.set(None);
        self.panel.orderOut(None);
    }

    fn reveal(&self, on: bool) {
        if self.revealed.replace(on) == on {
            return;
        }
        let panel = self.panel.clone();
        let changes = RcBlock::new(move |context: std::ptr::NonNull<NSAnimationContext>| {
            // SAFETY: AppKit passe un contexte valide pour la durée du bloc.
            unsafe { context.as_ref() }.setDuration(FADE);
            panel.animator().setAlphaValue(if on { 0.0 } else { 1.0 });
        });
        NSAnimationContext::runAnimationGroup_completionHandler(&changes, None);
    }
}

/// Ce qu'on verrait à cet endroit sans les menus : le fond d'écran, l'ombre que macOS pose
/// dessus, puis le fond de la barre, débarrassé de ses textes.
fn background(span: Span, bar: &Window, display: &CGRect, windows: &[Window]) -> Option<CFRetained<CGImage>> {
    let same = |w: &&Window| (w.frame.origin.x - display.origin.x).abs() < 1.0;
    let named = |name: &str| windows.iter().filter(same).find(|w| w.name == name);
    let wall = sky::capture(named("Wallpaper")?.id)?;
    let scale = CGImage::width(Some(&wall)) as f64 / display.size.width;
    let (width, height) =
        (((span.end - span.start) * scale).ceil() as usize, (bar.frame.size.height * scale).ceil() as usize);
    let space = CGColorSpace::new_device_rgb()?;
    // SAFETY: Core Graphics alloue lui-même la mémoire de l'image.
    let context = unsafe {
        CGBitmapContextCreate(
            std::ptr::null_mut(),
            width,
            height,
            8,
            0,
            Some(&space),
            CGImageAlphaInfo::PremultipliedLast.0,
        )
    }?;
    let crop = |image: &CGImage, x: f64, wide: f64| {
        let part = rect(x * scale, 0.0, wide * scale, height as f64);
        CGImage::with_image_in_rect(Some(image), part)
    };
    let draw = |image: Option<CFRetained<CGImage>>| {
        if let Some(image) = image {
            let place = rect(0.0, 0.0, width as f64, CGImage::height(Some(&image)) as f64);
            CGContext::draw_image(Some(&context), place, Some(&image));
        }
    };
    draw(crop(&wall, span.start, span.end - span.start));
    if let Some(shade) = named("underbelly").and_then(|w| sky::capture(w.id)) {
        draw(crop(&shade, span.start, span.end - span.start));
    }
    draw(sky::capture(bar.id).and_then(|whole| bare(&whole)));
    CGBitmapContextCreateImage(Some(&context))
}

/// Colonnes de la barre examinées pour en trouver le fond.
const COLUMNS: usize = 256;

/// Fond de la barre, en une seule colonne. Pendant un changement d'app, la barre montre encore
/// les anciens menus alors que l'accessibilité annonce les nouveaux : aucun endroit précis
/// n'est sûrement vide. On relève donc toute la largeur, où les textes sont minoritaires.
fn bare(bar: &CGImage) -> Option<CFRetained<CGImage>> {
    let height = CGImage::height(Some(bar));
    let mut pixels = vec![0u8; COLUMNS * height * 4];
    let context = canvas(pixels.as_mut_ptr(), COLUMNS, height)?;
    // Sans mélange entre colonnes voisines, un texte ne déborde pas sur le vide.
    CGContext::set_interpolation_quality(Some(&context), CGInterpolationQuality::None);
    CGContext::draw_image(Some(&context), rect(0.0, 0.0, COLUMNS as f64, height as f64), Some(bar));
    drop(context);
    let mut column = usual(&pixels, COLUMNS);
    let context = canvas(column.as_mut_ptr(), 1, height)?;
    // L'image copie les pixels : elle survit à `column`.
    CGBitmapContextCreateImage(Some(&context))
}

/// Contexte de dessin dans `pixels`, qui doit lui survivre et contenir `width * height * 4` octets.
fn canvas(pixels: *mut u8, width: usize, height: usize) -> Option<CFRetained<CGContext>> {
    let space = CGColorSpace::new_device_rgb()?;
    let alpha = CGImageAlphaInfo::PremultipliedLast.0;
    // SAFETY: les appelants gardent le tampon, de la bonne taille, plus longtemps que le contexte.
    unsafe { CGBitmapContextCreate(pixels.cast(), width, height, 8, width * 4, Some(&space), alpha) }
}

/// Couleur médiane de chaque ligne de pixels.
fn usual(pixels: &[u8], width: usize) -> Vec<u8> {
    let middle = |line: &[u8], channel: usize| {
        let mut values: Vec<u8> = line.iter().skip(channel).step_by(4).copied().collect();
        *values.select_nth_unstable(width / 2).1
    };
    pixels.chunks_exact(width * 4).flat_map(|line| (0..4).map(move |c| middle(line, c))).collect()
}

/// Le haut du fond d'écran est sombre : macOS y écrit en blanc. `None` sans l'autorisation de le voir.
pub fn dark(display: &Display, height: f64, windows: &[Window]) -> Option<bool> {
    let same = |w: &&Window| (w.frame.origin.x - display.flipped.origin.x).abs() < 1.0;
    let wall = sky::capture(windows.iter().filter(same).find(|w| w.name == "Wallpaper")?.id)?;
    let wide = CGImage::width(Some(&wall)) as f64;
    let part = rect(0.0, 0.0, wide, height * wide / display.frame.size.width);
    let strip = CGImage::with_image_in_rect(Some(&wall), part)?;
    let mut pixel = [0u8; 4];
    let context = canvas(pixel.as_mut_ptr(), 1, 1)?;
    // Réduite à un pixel, l'image donne sa couleur moyenne.
    CGContext::draw_image(Some(&context), rect(0.0, 0.0, 1.0, 1.0), Some(&strip));
    drop(context);
    Some(luminance(pixel) < 0.6)
}

fn luminance([red, green, blue, _]: [u8; 4]) -> f64 {
    (0.2126 * f64::from(red) + 0.7152 * f64::from(green) + 0.0722 * f64::from(blue)) / 255.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_from_the_first_menu_to_the_last() {
        let items = [(10.0, 34.0), (43.0, 71.0), (113.0, 64.0), (489.0, 50.0)];
        assert_eq!(span(&items), Some(Span { name: 43.0, start: 115.0, end: 539.0 }));
    }

    #[test]
    fn forgets_which_screen_the_menus_were_read_on() {
        let items = [(-1430.0, 34.0), (-1397.0, 71.0), (-1327.0, 64.0), (-951.0, 50.0)];
        assert_eq!(span(&items), Some(Span { name: 43.0, start: 115.0, end: 539.0 }));
    }

    #[test]
    fn tells_light_from_dark() {
        assert!(luminance([0, 0, 0, 255]) < 0.01 && luminance([255, 255, 255, 255]) > 0.99);
    }

    /// Une barre presque transparente, avec les textes blancs de l'app qu'on vient de quitter.
    #[test]
    fn never_mistakes_a_title_for_the_background() {
        let (width, height) = (40, 3);
        let mut pixels = [0, 0, 0, 1].repeat(width * height);
        for x in 5..20 {
            let at = (width + x) * 4;
            pixels[at..at + 4].copy_from_slice(&[255; 4]);
        }
        assert_eq!(usual(&pixels, width), [0, 0, 0, 1].repeat(height));
    }

    #[test]
    fn an_app_without_menus_has_nothing_to_hide() {
        assert_eq!(span(&[(10.0, 34.0), (43.0, 71.0)]), None);
    }
}
