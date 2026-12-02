use gtk::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

struct ServerRow {
    name: String,
    details: String,
    image: gtk::Image,
    check: gtk::Image,
}

pub struct ServerPicker {
    button: gtk::MenuButton,
    popup: gtk::Popover,
    list: gtk::ListBox,
    search: gtk::SearchEntry,
    label: gtk::Label,
    image: gtk::Image,
    selected: RefCell<String>,
    rows: RefCell<HashMap<String, ServerRow>>,
    icons: RefCell<HashMap<String, gtk::gdk_pixbuf::Pixbuf>>,
    pending: RefCell<Option<String>>,
}

impl ServerPicker {
    pub fn new(selected: &str, tooltip: &str) -> Rc<Self> {
        let button = gtk::MenuButton::builder().tooltip_text(tooltip).build();
        button.add_css_class("server-picker");
        let caption = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let image = gtk::Image::new();
        let label = gtk::Label::new(None);
        label.set_xalign(0.0);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_max_width_chars(28);
        label.set_hexpand(true);
        caption.append(&image);
        caption.append(&label);
        caption.append(&gtk::Image::from_icon_name("pan-down-symbolic"));
        button.set_child(Some(&caption));

        let popup = gtk::Popover::new();
        popup.set_has_arrow(false);
        popup.set_position(gtk::PositionType::Top);
        popup.add_css_class("server-popup");
        let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
        content.set_size_request(350, -1);
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Найти сервер")
            .build();
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("server-list");
        let empty = gtk::Label::new(Some("Серверы не найдены"));
        empty.add_css_class("secondary-text");
        empty.set_margin_top(16);
        empty.set_margin_bottom(16);
        list.set_placeholder(Some(&empty));
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(330)
            .child(&list)
            .build();
        content.append(&search);
        content.append(&scroll);
        popup.set_child(Some(&content));
        button.set_popover(Some(&popup));

        let picker = Rc::new(Self {
            button,
            popup,
            list,
            search,
            label,
            image,
            selected: RefCell::new(selected.to_owned()),
            rows: RefCell::new(HashMap::new()),
            icons: RefCell::new(HashMap::new()),
            pending: RefCell::new(None),
        });
        let weak = Rc::downgrade(&picker);
        picker.list.set_filter_func(move |row| {
            let Some(picker) = weak.upgrade() else {
                return false;
            };
            let query = picker.search.text().trim().to_lowercase();
            query.is_empty()
                || picker
                    .rows
                    .borrow()
                    .get(row.widget_name().as_str())
                    .is_some_and(|server| server.name.to_lowercase().contains(&query))
        });
        let list = picker.list.downgrade();
        picker.search.connect_search_changed(move |_| {
            if let Some(list) = list.upgrade() {
                list.invalidate_filter();
            }
        });
        let weak = Rc::downgrade(&picker);
        picker.list.connect_row_activated(move |_, row| {
            if let Some(picker) = weak.upgrade() {
                picker.select(row);
            }
        });
        let weak = Rc::downgrade(&picker);
        picker.search.connect_activate(move |_| {
            let Some(picker) = weak.upgrade() else { return };
            picker.list.invalidate_filter();
            let mut index = 0;
            while let Some(row) = picker.list.row_at_index(index) {
                if row.is_child_visible() {
                    picker.select(&row);
                    break;
                }
                index += 1;
            }
        });
        let weak = Rc::downgrade(&picker);
        picker.popup.connect_closed(move |_| {
            if let Some(picker) = weak.upgrade() {
                picker.search.set_text("");
                let pending = picker.pending.borrow_mut().take();
                if let Some(entries) = pending {
                    picker.fill_now(&entries);
                }
            }
        });
        let search = picker.search.downgrade();
        let scroll = scroll.downgrade();
        picker.popup.connect_map(move |_| {
            let search = search.clone();
            let scroll = scroll.clone();
            gtk::glib::idle_add_local_once(move || {
                if let Some(search) = search.upgrade() {
                    search.grab_focus();
                }
                if let Some(scroll) = scroll.upgrade() {
                    let adjustment = scroll.vadjustment();
                    adjustment.set_value(adjustment.lower());
                }
            });
        });
        picker
    }

    pub fn widget(&self) -> &gtk::MenuButton {
        &self.button
    }

    pub fn active_id(&self) -> Option<String> {
        let address = self.selected.borrow();
        (!address.is_empty()).then(|| address.clone())
    }

    pub fn fill(&self, entries: &str) {
        if self.popup.is_visible() {
            self.pending.replace(Some(entries.to_owned()));
            return;
        }
        self.fill_now(entries);
    }

    fn fill_now(&self, entries: &str) {
        while let Some(row) = self.list.row_at_index(0) {
            self.list.remove(&row);
        }
        self.rows.borrow_mut().clear();
        for line in entries.lines() {
            let Some((caption, value)) = line.split_once('\t') else {
                continue;
            };
            let (address, badge) = value.split_once('\t').unwrap_or((value, ""));
            let (name, details) = caption.split_once(" · ").unwrap_or((caption, ""));
            let row = gtk::ListBoxRow::new();
            row.set_widget_name(address);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            line.add_css_class("server-row");
            let image = gtk::Image::from_icon_name("network-server-symbolic");
            if let Some(icon) = self.icons.borrow().get(address) {
                image.set_from_pixbuf(Some(icon));
            }
            line.append(&image);

            let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
            text.set_hexpand(true);
            let title = gtk::Label::new(Some(name));
            title.add_css_class("server-name");
            title.set_xalign(0.0);
            text.append(&title);
            if !details.is_empty() {
                let info = gtk::Label::new(Some(details));
                info.add_css_class("secondary-text");
                info.set_xalign(0.0);
                text.append(&info);
            }
            line.append(&text);

            if !badge.is_empty() {
                let label = gtk::Label::new(Some(badge));
                label.add_css_class("server-badge");
                line.append(&label);
            }

            let check = gtk::Image::from_icon_name("object-select-symbolic");
            check.set_opacity(0.0);
            check.add_css_class("server-check");
            line.append(&check);
            row.set_child(Some(&line));
            self.rows.borrow_mut().insert(
                address.to_owned(),
                ServerRow {
                    name: name.to_owned(),
                    details: details.to_owned(),
                    image,
                    check,
                },
            );
            self.list.append(&row);
        }
        self.update_selection();
    }

    pub fn set_icon(&self, address: &str, path: &str) {
        if self.icons.borrow().contains_key(address) {
            return;
        }
        if let Ok(icon) = gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(path, 24, 24, true) {
            self.icons
                .borrow_mut()
                .insert(address.to_owned(), icon.clone());
            if let Some(row) = self.rows.borrow().get(address) {
                row.image.set_from_pixbuf(Some(&icon));
            }
            if self.selected.borrow().as_str() == address {
                self.image.set_from_pixbuf(Some(&icon));
            }
        }
    }

    fn select(&self, row: &gtk::ListBoxRow) {
        self.selected.replace(row.widget_name().into());
        self.update_selection();
        self.popup.popdown();
    }

    fn update_selection(&self) {
        let selected = self.selected.borrow();
        let rows = self.rows.borrow();
        for (address, row) in rows.iter() {
            row.check.set_opacity(if address == selected.as_str() {
                1.0
            } else {
                0.0
            });
        }
        let label = if let Some(row) = rows.get(selected.as_str()) {
            if row.details.is_empty() {
                row.name.clone()
            } else {
                format!("{} · {}", row.name, row.details)
            }
        } else if selected.is_empty() {
            "Выбери сервер".to_owned()
        } else {
            selected.clone()
        };
        self.label.set_text(&label);
        self.image
            .set_from_pixbuf(self.icons.borrow().get(selected.as_str()));
    }
}
