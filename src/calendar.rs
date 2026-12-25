//! Calendrier du mois, déroulé depuis la barre des menus, avec les rendez-vous de macOS.

use crate::app;
use crate::date::Day;
use crate::lang::t;
use crate::settings::Flag;
use crate::ui::{self, fix_height, fix_width, label, note, rect, stack, symbol_button};
use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2_app_kit::{
    NSBezierPath, NSButton, NSColor, NSFont, NSFontAttributeName, NSFontWeightMedium, NSFontWeightRegular,
    NSFontWeightSemibold, NSImage, NSStackView, NSStringDrawing, NSTextAlignment, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_event_kit::{EKAuthorizationStatus, EKEntityType, EKEvent, EKEventStore};
use objc2_foundation::{NSDate, NSDateFormatter, NSDictionary, NSError, NSString};
use std::cell::{Cell, OnceCell, RefCell};

const CELL: f64 = 32.0;
const WIDTH: f64 = CELL * 7.0;
const WEEK: f64 = 26.0;
/// Au-delà, la liste dépasserait l'écran.
const MOST_EVENTS: usize = 8;

/// Rendez-vous, prêt à afficher.
#[derive(Clone)]
struct Event {
    title: String,
    start: f64,
    end: f64,
    all_day: bool,
    color: Option<Retained<NSColor>>,
}

pub struct Calendar {
    month: Cell<Day>,
    chosen: Cell<Day>,
    store: OnceCell<Retained<EKEventStore>>,
    events: RefCell<Vec<Event>>,
}

impl Default for Calendar {
    fn default() -> Self {
        let today = Day::today();
        Self {
            month: Cell::new(today.month_start(0)),
            chosen: Cell::new(today),
            store: OnceCell::new(),
            events: RefCell::default(),
        }
    }
}

fn formatted(day: Day, template: &str) -> String {
    let formatter = NSDateFormatter::new();
    formatter.setLocalizedDateFormatFromTemplate(&NSString::from_str(template));
    formatter.stringFromDate(&NSDate::dateWithTimeIntervalSince1970(day.midnight() + 43_200.0)).to_string()
}

fn hour(time: f64) -> String {
    let formatter = NSDateFormatter::new();
    formatter.setLocalizedDateFormatFromTemplate(&NSString::from_str("jmm"));
    formatter.stringFromDate(&NSDate::dateWithTimeIntervalSince1970(time)).to_string()
}

fn granted() -> bool {
    // SAFETY: simple lecture d'état.
    let status = unsafe { EKEventStore::authorizationStatusForEntityType(EKEntityType::Event) };
    status == EKAuthorizationStatus::FullAccess
}

/// Icône de la barre : une page de calendrier avec le jour. Celle de macOS (« 25.calendar »)
/// est illisible à cette taille sur un écran ordinaire.
pub fn icon(day: Day) -> Retained<NSImage> {
    let draw = RcBlock::new(move |_: CGRect| {
        NSColor::blackColor().set();
        let page =
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect(0.5, 0.5, 18.0, 16.0), 4.0, 4.0);
        page.stroke();
        page.addClip();
        NSBezierPath::fillRect(rect(0.0, 13.0, 19.0, 4.0));
        let number = NSString::from_str(&day.day.to_string());
        // SAFETY: constantes exportées par AppKit, chacune avec une valeur du bon type.
        unsafe {
            let font = NSFont::monospacedDigitSystemFontOfSize_weight(11.0, NSFontWeightSemibold);
            let style = NSDictionary::<NSString, AnyObject>::from_slices(&[NSFontAttributeName], &[&font]);
            let size = number.sizeWithAttributes(Some(&style));
            let place = CGPoint::new((19.0 - size.width) / 2.0, 6.9 - size.height / 2.0);
            number.drawAtPoint_withAttributes(place, Some(&style));
        }
        Bool::YES
    });
    let image = NSImage::imageWithSize_flipped_drawingHandler(CGSize::new(19.0, 17.0), false, &draw);
    image.setTemplate(true);
    image
}

impl Calendar {
    /// À chaque ouverture, on revient au jour même.
    pub fn reset(&self) {
        let today = Day::today();
        self.month.set(today.month_start(0));
        self.chosen.set(today);
        self.load();
    }

    fn load(&self) {
        self.events.borrow_mut().clear();
        if !Flag::Events.get() || !granted() {
            return;
        }
        // SAFETY: appels d'EventKit depuis le fil principal, dates valides.
        unsafe {
            let store = self.store.get_or_init(|| EKEventStore::new());
            let first = self.month.get().grid_start();
            let range = store.predicateForEventsWithStartDate_endDate_calendars(
                &NSDate::dateWithTimeIntervalSince1970(first.midnight()),
                &NSDate::dateWithTimeIntervalSince1970(first.plus(42).midnight()),
                None,
            );
            let one = |event: Retained<EKEvent>| Event {
                title: event.title().to_string(),
                start: event.startDate().timeIntervalSince1970(),
                end: event.endDate().timeIntervalSince1970(),
                all_day: event.isAllDay(),
                color: event.calendar().map(|c| c.color()),
            };
            let mut events: Vec<Event> = store.eventsMatchingPredicate(&range).iter().map(one).collect();
            events.sort_by(|a, b| b.all_day.cmp(&a.all_day).then(a.start.total_cmp(&b.start)));
            self.events.replace(events);
        }
    }

    fn on(&self, day: Day) -> Vec<Event> {
        let (start, end) = (day.midnight(), day.plus(1).midnight());
        let events = self.events.borrow();
        events.iter().filter(|e| e.start < end && (e.end > start || e.start >= start)).cloned().collect()
    }

    fn turn(&self, months: i32) {
        self.month.set(self.month.get().month_start(months));
        self.load();
    }

    pub fn view(&self, mtm: MainThreadMarker) -> Retained<NSStackView> {
        let weeks = Flag::Weeks.get();
        let width = WIDTH + if weeks { WEEK } else { 0.0 };
        let mut lines: Vec<Retained<NSView>> = Vec::new();
        let mut add = |line: &NSView| lines.push(objc2::Message::retain(line));

        let title = label(&capital(&formatted(self.month.get(), "MMMMy")), 15.0, true, mtm);
        let turn = |symbol: &str, hint: &str, months: i32| {
            symbol_button(symbol, hint, mtm, move || {
                app::with(|app| {
                    app.calendar.turn(months);
                    app.show_calendar();
                });
            })
        };
        let previous = turn("chevron.left", t("Mois précédent", "Previous month"), -1);
        let next = turn("chevron.right", t("Mois suivant", "Next month"), 1);
        let today = symbol_button("circle.fill", t("Aujourd'hui", "Today"), mtm, || {
            app::with(|app| {
                app.calendar.reset();
                app.show_calendar();
            });
        });
        let head = stack(false, 8.0, &[&title, &ui::spacer(mtm), &previous, &today, &next], mtm);
        fix_width(&head, width);
        add(&head);

        let mut names: Vec<Retained<NSView>> = Vec::new();
        if weeks {
            names.push(small("", WEEK, mtm));
        }
        let monday = Day::new(2026, 12, 21);
        for index in 0..7 {
            let name = formatted(monday.plus(index), "ccccc");
            names.push(small(&name, CELL, mtm));
        }
        add(&row(&names, mtm));

        let first = self.month.get().grid_start();
        let next_month = self.month.get().month_start(1);
        for week in 0..6 {
            let monday = first.plus(week * 7);
            if monday >= next_month {
                break;
            }
            let mut cells: Vec<Retained<NSView>> = Vec::new();
            if weeks {
                cells.push(small(&monday.week().to_string(), WEEK, mtm));
            }
            for index in 0..7 {
                cells.push(self.cell(monday.plus(index), mtm));
            }
            add(&row(&cells, mtm));
        }
        self.agenda(width, &mut add, mtm);

        let views: Vec<&NSView> = lines.iter().map(|l| &**l).collect();
        let whole = stack(true, 4.0, &views, mtm);
        whole.setCustomSpacing_afterView(10.0, &head);
        ui::sheet(&whole, width);
        whole
    }

    fn agenda(&self, width: f64, add: &mut impl FnMut(&NSView), mtm: MainThreadMarker) {
        if !Flag::Events.get() || !granted() {
            let show = ui::button(t("Afficher mes rendez-vous…", "Show my events…"), mtm, request);
            add(&show);
            return;
        }
        add(&label(&capital(&formatted(self.chosen.get(), "EEEEdMMMM")), 13.0, true, mtm));
        let events = self.on(self.chosen.get());
        if events.is_empty() {
            add(&note(t("Aucun rendez-vous", "No events"), width, mtm));
        }
        for event in events.iter().take(MOST_EVENTS) {
            let time = if event.all_day { t("Journée", "All day").to_string() } else { hour(event.start) };
            let time = label(&time, 12.0, false, mtm);
            time.setTextColor(Some(&NSColor::secondaryLabelColor()));
            fix_width(&time, 56.0);
            let dot = label("●", 9.0, false, mtm);
            dot.setTextColor(event.color.as_deref());
            let title = label(&event.title, 13.0, false, mtm);
            title.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
            fix_width(&title, width - 56.0 - 24.0);
            add(&stack(false, 6.0, &[&time, &dot, &title], mtm));
        }
        if events.len() > MOST_EVENTS {
            let more = events.len() - MOST_EVENTS;
            add(&note(&format!("+ {more} {}", t("autres", "more")), width, mtm));
        }
    }

    fn cell(&self, day: Day, mtm: MainThreadMarker) -> Retained<NSView> {
        let button = ui::button(&day.day.to_string(), mtm, move || {
            app::with(|app| {
                app.calendar.chosen.set(day);
                app.show_calendar();
            });
        });
        let (today, chosen) = (day == Day::today(), day == self.chosen.get());
        let inside = day.month == self.month.get().month;
        button.setBordered(false);
        // SAFETY: constantes exportées par AppKit.
        let weight = unsafe { if today { NSFontWeightSemibold } else { NSFontWeightRegular } };
        button.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(13.0, weight)));
        let color = match (today, inside) {
            (true, _) => NSColor::whiteColor(),
            (_, true) => NSColor::labelColor(),
            _ => NSColor::tertiaryLabelColor(),
        };
        button.setContentTintColor(Some(&color));
        button.setWantsLayer(true);
        if let Some(layer) = button.layer() {
            layer.setCornerRadius(CELL / 2.0);
            let fill = if today {
                Some(NSColor::controlAccentColor())
            } else if chosen {
                Some(NSColor::quaternaryLabelColor())
            } else {
                None
            };
            layer.setBackgroundColor(fill.map(|c| c.CGColor()).as_deref());
        }
        fix_width(&button, CELL);
        fix_height(&button, CELL);
        let title = formatted(day, "EEEEdMMMMy");
        let events = self.on(day).len();
        if events > 0 {
            let dot = label("•", 11.0, true, mtm);
            let color = if today { NSColor::whiteColor() } else { NSColor::controlAccentColor() };
            dot.setTextColor(Some(&color));
            dot.setAlignment(NSTextAlignment::Center);
            dot.setFrame(ui::rect(0.0, if button.isFlipped() { CELL - 13.0 } else { -1.0 }, CELL, 14.0));
            button.addSubview(&dot);
        }
        button.setToolTip(Some(&NSString::from_str(&title)));
        as_view(&button)
    }
}

fn as_view(button: &NSButton) -> Retained<NSView> {
    let view: &NSView = button;
    objc2::Message::retain(view)
}

fn row(cells: &[Retained<NSView>], mtm: MainThreadMarker) -> Retained<NSStackView> {
    let views: Vec<&NSView> = cells.iter().map(|c| &**c).collect();
    stack(false, 0.0, &views, mtm)
}

fn small(text: &str, width: f64, mtm: MainThreadMarker) -> Retained<NSView> {
    let label = label(text, 11.0, false, mtm);
    // SAFETY: constante exportée par AppKit.
    let weight = unsafe { NSFontWeightMedium };
    label.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(10.0, weight)));
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    label.setAlignment(NSTextAlignment::Center);
    fix_width(&label, width);
    let view: &NSView = &label;
    objc2::Message::retain(view)
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|c| c.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_default()
}

/// Demande l'accès au calendrier de macOS ; déjà refusé, il se redonne dans les Réglages.
pub fn request() {
    Flag::Events.set(true);
    // SAFETY: simple lecture d'état.
    let status = unsafe { EKEventStore::authorizationStatusForEntityType(EKEntityType::Event) };
    if status != EKAuthorizationStatus::NotDetermined {
        if !granted() {
            crate::permissions::open_settings("Privacy_Calendars");
        }
        return shown();
    }
    let answer = RcBlock::new(|_: Bool, _: *mut NSError| {
        dispatch2::DispatchQueue::main().exec_async(shown);
    });
    // SAFETY: EventKit copie le bloc.
    unsafe {
        let store = EKEventStore::new();
        store.requestFullAccessToEventsWithCompletion(RcBlock::as_ptr(&answer));
        // Le magasin doit vivre jusqu'à la réponse, qui peut attendre l'utilisateur.
        std::mem::forget(store);
    }
}

fn shown() {
    app::with(|app| {
        app.calendar.load();
        app.show_calendar();
    });
}
