use std::cmp::Ordering as StdOrdering;

use glib::prelude::*;
use gtk::prelude::*;
use gtk4 as gtk;

use network_scanner::model::{Row, RowStatus, SortKey, compare};

struct ColumnSpec {
    title: &'static str,
    key: SortKey,
    render: fn(&Row) -> String,
    expand: bool,
    changed: Option<fn(&Row) -> bool>,
    /// CSS class for the cell text; manual names render bright, discovered ones dim.
    color: Option<fn(&Row) -> &'static str>,
}

const COLUMNS: [ColumnSpec; 6] = [
    ColumnSpec {
        title: "IP",
        key: SortKey::Ip,
        render: |row| row.ip.to_string(),
        expand: false,
        changed: None,
        color: None,
    },
    ColumnSpec {
        title: "Ports open",
        key: SortKey::Ports,
        render: Row::ports_text,
        expand: false,
        changed: Some(|row| row.changed.ports),
        color: None,
    },
    ColumnSpec {
        title: "Name",
        key: SortKey::Name,
        render: Row::name_text,
        expand: true,
        // A manual name hides the discovered hostname, so its changes are ignored.
        changed: Some(|row| row.changed.hostname && row.custom_name.is_none()),
        color: Some(|row| {
            if row.custom_name.is_some() {
                "name-manual"
            } else {
                "name-discovered"
            }
        }),
    },
    ColumnSpec {
        title: "Ping",
        key: SortKey::Ping,
        render: Row::ping_text,
        expand: false,
        changed: None,
        color: None,
    },
    ColumnSpec {
        title: "MAC address",
        key: SortKey::Mac,
        render: Row::mac_text,
        expand: false,
        changed: Some(|row| row.changed.mac),
        color: None,
    },
    ColumnSpec {
        title: "MAC vendor",
        key: SortKey::Vendor,
        render: Row::vendor_text,
        expand: true,
        changed: Some(|row| row.changed.vendor),
        color: None,
    },
];

pub fn build(
    list: &gio::ListStore,
) -> (gtk::ScrolledWindow, gtk::ColumnView, gtk::SingleSelection) {
    let view = gtk::ColumnView::new(None::<gtk::SelectionModel>);
    view.set_hexpand(true);
    view.set_vexpand(true);
    view.set_show_row_separators(true);
    view.set_show_column_separators(true);

    let mut ip_column = None;
    for spec in COLUMNS {
        let column = make_column(spec);
        if ip_column.is_none() {
            ip_column = Some(column.clone());
        }
        view.append_column(&column);
    }

    let sort_model = gtk::SortListModel::new(Some(list.clone()), view.sorter());
    let selection = gtk::SingleSelection::new(Some(sort_model));
    selection.set_autoselect(false);
    view.set_model(Some(&selection));
    if let Some(column) = ip_column {
        view.sort_by_column(Some(&column), gtk::SortType::Ascending);
    }

    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_child(Some(&view));
    scrolled.set_vexpand(true);
    scrolled.set_hexpand(true);
    (scrolled, view, selection)
}

fn make_column(spec: ColumnSpec) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, object| {
        let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let label = gtk::Label::new(None);
        label.set_xalign(0.0);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_margin_start(6);
        label.set_margin_end(6);
        label.set_margin_top(2);
        label.set_margin_bottom(2);
        item.set_child(Some(&label));
    });

    let render = spec.render;
    let changed = spec.changed;
    let color = spec.color;
    factory.connect_bind(move |_, object| {
        let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(row_object) = item.item() else {
            return;
        };
        let Ok(boxed) = row_object.downcast::<glib::BoxedAnyObject>() else {
            return;
        };
        let row = boxed.borrow::<Row>();
        let Some(label) = item.child().and_downcast::<gtk::Label>() else {
            return;
        };
        label.set_label(&render(&row));
        label.remove_css_class("name-manual");
        label.remove_css_class("name-discovered");
        label.remove_css_class("row-new");
        label.remove_css_class("row-missing");
        label.remove_css_class("cell-changed");
        if let Some(color) = color {
            label.add_css_class(color(&row));
        }
        match row.status {
            RowStatus::New => label.add_css_class("row-new"),
            RowStatus::Missing => label.add_css_class("row-missing"),
            RowStatus::Alive => {
                if changed.is_some_and(|changed| changed(&row)) {
                    label.add_css_class("cell-changed");
                }
            }
        }
    });

    let key = spec.key;
    let column = gtk::ColumnViewColumn::new(Some(spec.title), Some(factory));
    column.set_resizable(true);
    column.set_expand(spec.expand);
    column.set_sorter(Some(&gtk::CustomSorter::new(move |left, right| {
        compare_objects(left, right, key)
    })));
    column
}

fn compare_objects(left: &glib::Object, right: &glib::Object, key: SortKey) -> gtk::Ordering {
    let (Some(left), Some(right)) = (
        left.downcast_ref::<glib::BoxedAnyObject>(),
        right.downcast_ref::<glib::BoxedAnyObject>(),
    ) else {
        return gtk::Ordering::Equal;
    };
    let left = left.borrow::<Row>();
    let right = right.borrow::<Row>();
    match compare(&left, &right, key) {
        StdOrdering::Less => gtk::Ordering::Smaller,
        StdOrdering::Equal => gtk::Ordering::Equal,
        StdOrdering::Greater => gtk::Ordering::Larger,
    }
}
