//! Panneau du bouton principal : le volume de chaque app.

use crate::lang::t;
use crate::settings::{self, Flag};
use crate::sky::{self, Grant};
use crate::sound::{self, App};
use crate::ui::{self, fix_height, fix_width, label, note, stack, symbol_button};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, Message};
use objc2_app_kit::{
    NSApplicationActivationPolicy, NSColor, NSImageView, NSLineBreakMode, NSRunningApplication, NSSlider,
    NSStackView, NSTextAlignment, NSView, NSWorkspace,
};
use objc2_foundation::{NSEdgeInsets, NSString};
use std::collections::HashMap;

const WIDTH: f64 = 320.0;

/// Apps utiles à montrer : celles qui jouent, celles qu'on a réglées, et les vraies apps ouvertes.
pub fn shown() -> Vec<App> {
    let volumes = settings::volumes();
    let regular = |id: &str| {
        let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(id));
        apps.iter().any(|a| a.activationPolicy() == NSApplicationActivationPolicy::Regular)
    };
    let mut apps = sound::list();
    apps.retain(|a| a.playing || volumes.contains_key(&a.id) || regular(&a.id));
    apps.sort_by_key(|a| !a.playing);
    apps
}

pub fn view(mtm: MainThreadMarker) -> Retained<NSStackView> {
    let mut lines: Vec<Retained<NSView>> = Vec::new();
    let mut add = |line: &NSView| lines.push(line.retain());

    let title = label(t("Volume des apps", "App volume"), 15.0, true, mtm);
    let gear = symbol_button("gearshape", t("Réglages", "Settings"), mtm, || {
        crate::app::with(|app| {
            app.close_popover();
            app.window.show(app.mtm);
        });
    });
    let head = stack(false, 12.0, &[&title, &ui::spacer(mtm), &gear], mtm);
    fix_width(&head, WIDTH);
    add(&head);

    if !Flag::Sound.get() {
        add(&note(t("Le réglage du son est désactivé.", "Volume control is off."), WIDTH, mtm));
    } else if sky::audio_grant() == Grant::No {
        let why = t(
            "macOS empêche Passerelle de régler le son. Autorisez-la dans « Enregistrement audio du système ».",
            "macOS keeps Passerelle from changing volume. Allow it under “System Audio Recording”.",
        );
        add(&note(why, WIDTH, mtm));
        add(&ui::button(t("Ouvrir les Réglages…", "Open Settings…"), mtm, || {
            crate::permissions::open_settings("Privacy_AudioCapture");
        }));
    } else {
        let (apps, volumes) = (shown(), settings::volumes());
        if apps.is_empty() {
            let none = t("Aucune app n'a encore joué de son.", "No app has played sound yet.");
            add(&note(none, WIDTH, mtm));
        }
        for app in &apps {
            add(&row(app, &volumes, 96.0, mtm));
        }
    }
    let views: Vec<&NSView> = lines.iter().map(|l| &**l).collect();
    let whole = stack(true, 10.0, &views, mtm);
    ui::sheet(&whole, WIDTH);
    whole
}

/// Les mêmes curseurs, pour la fenêtre des réglages.
pub fn rows(width: f64, mtm: MainThreadMarker) -> Vec<Retained<NSView>> {
    let volumes = settings::volumes();
    let line = |app: &App| {
        let row = row(app, &volumes, 150.0, mtm);
        row.setEdgeInsets(NSEdgeInsets { top: 6.0, left: 12.0, bottom: 6.0, right: 12.0 });
        fix_width(&row, width);
        fix_height(&row, 36.0);
        Retained::into_super(row)
    };
    shown().iter().map(line).collect()
}

fn row(
    app: &App,
    volumes: &HashMap<String, f32>,
    name_width: f64,
    mtm: MainThreadMarker,
) -> Retained<NSStackView> {
    let icon = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(&app.path));
    let picture = NSImageView::imageViewWithImage(&icon, mtm);
    fix_width(&picture, 24.0);
    fix_height(&picture, 24.0);
    if !app.playing {
        picture.setAlphaValue(0.55);
    }
    let name = label(&app.name, 13.0, false, mtm);
    name.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    name.setToolTip(Some(&NSString::from_str(&app.name)));
    fix_width(&name, name_width);

    let volume = volumes.get(&app.id).copied().unwrap_or(1.0);
    let percent = label(&percentage(volume), 12.0, false, mtm);
    percent.setTextColor(Some(&NSColor::secondaryLabelColor()));
    percent.setAlignment(NSTextAlignment::Right);
    fix_width(&percent, 44.0);

    // SAFETY: curseur sans cible, `ui::on` la pose ensuite.
    let slider = unsafe {
        NSSlider::sliderWithValue_minValue_maxValue_target_action(
            f64::from(volume),
            0.0,
            1.0,
            None,
            None,
            mtm,
        )
    };
    slider.setContinuous(true);
    objc2_app_kit::NSAccessibility::setAccessibilityLabel(&*slider, Some(&NSString::from_str(&app.name)));
    let id = app.id.clone();
    let shown = percent.clone();
    ui::on(&*slider, move |s: &NSSlider| {
        let volume = s.doubleValue() as f32;
        settings::set_volume(&id, volume);
        sound::set_volume(&id, volume);
        shown.setStringValue(&NSString::from_str(&percentage(volume)));
    });
    stack(false, 10.0, &[&picture, &name, &slider, &percent], mtm)
}

fn percentage(volume: f32) -> String {
    format!("{:.0} %", volume * 100.0)
}
