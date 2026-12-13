#![allow(deprecated)]

use std::cell::RefCell;
use std::rc::Rc;

use gtk4 as gtk;
use libadwaita as adw;

use adw::prelude::*;

use network_scanner::settings::{self, Settings, Theme};

pub fn apply_theme(theme: Theme) {
    let scheme = match theme {
        Theme::System => adw::ColorScheme::Default,
        Theme::Light => adw::ColorScheme::ForceLight,
        Theme::Dark => adw::ColorScheme::ForceDark,
    };
    adw::StyleManager::default().set_color_scheme(scheme);
}

pub fn open(
    parent: &adw::ApplicationWindow,
    settings: Rc<RefCell<Settings>>,
    on_message: impl Fn(String) + 'static,
) {
    let window = adw::PreferencesWindow::builder()
        .title("Settings")
        .modal(true)
        .transient_for(parent)
        .default_width(540)
        .build();

    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    group.set_title("Scanning");

    let ports_row = adw::EntryRow::new();
    ports_row.set_title("Ports to scan");
    ports_row.set_text(&settings::format_ports(&settings.borrow().ports));
    ports_row.set_tooltip_text(Some("Comma or space separated ports, 1-65535"));

    let settings_ref = settings.borrow();
    let adjustment = gtk::Adjustment::new(
        settings_ref.connect_timeout_ms as f64,
        settings::TIMEOUT_MIN_MS as f64,
        settings::TIMEOUT_MAX_MS as f64,
        50.0,
        500.0,
        0.0,
    );
    let selected_theme = settings_ref.theme;
    drop(settings_ref);

    let timeout_row = adw::SpinRow::new(Some(&adjustment), 50.0, 0);
    timeout_row.set_title("Port connect timeout");
    timeout_row.set_subtitle("Milliseconds");

    group.add(&ports_row);
    group.add(&timeout_row);
    page.add(&group);

    let appearance = adw::PreferencesGroup::new();
    appearance.set_title("Appearance");
    let theme_row = adw::ComboRow::new();
    theme_row.set_title("Theme");
    let labels: Vec<&str> = Theme::ALL.iter().map(|theme| theme.label()).collect();
    theme_row.set_model(Some(&gtk::StringList::new(&labels)));
    theme_row.set_selected(selected_theme.index());
    appearance.add(&theme_row);
    page.add(&appearance);

    window.add(&page);

    {
        let settings = settings.clone();
        theme_row.connect_selected_notify(move |row| {
            let theme = Theme::from_index(row.selected());
            settings.borrow_mut().theme = theme;
            apply_theme(theme);
        });
    }

    let on_message = Rc::new(on_message);
    let ports_close = ports_row.clone();
    let timeout_close = timeout_row.clone();
    let theme_close = theme_row.clone();
    window.connect_close_request(move |_| {
        let text = ports_close.text();
        match settings::parse_ports(&text) {
            Ok(ports) => {
                ports_close.remove_css_class("error");
                let mut settings = settings.borrow_mut();
                settings.ports = ports;
                settings.connect_timeout_ms = timeout_close.value().round() as u64;
                settings.theme = Theme::from_index(theme_close.selected());
                settings.normalize();
                if let Err(error) = settings.save() {
                    on_message(format!("Could not save settings: {error}"));
                }
            }
            Err(error) => {
                ports_close.add_css_class("error");
                on_message(format!("Ports not saved: {error}"));
            }
        }
        glib::Propagation::Proceed
    });

    window.present();
}
