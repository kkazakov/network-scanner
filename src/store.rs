use std::net::Ipv4Addr;

use gio::prelude::*;
use glib::BoxedAnyObject;

use crate::model::{ChangedFields, Row, RowStatus};
use crate::range::Range;

/// Result table: one boxed [`Row`] per IP, kept in scan order.
pub struct Results {
    list: gio::ListStore,
    generation: u64,
    had_prior: bool,
    scanned: Range,
}

impl Default for Results {
    fn default() -> Self {
        Self::new()
    }
}

impl Results {
    pub fn new() -> Self {
        Self {
            list: gio::ListStore::new::<BoxedAnyObject>(),
            generation: 0,
            had_prior: false,
            scanned: Range::new(Ipv4Addr::UNSPECIFIED, Ipv4Addr::UNSPECIFIED),
        }
    }

    pub fn list(&self) -> &gio::ListStore {
        &self.list
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Starts a new generation, remembers whether results existed, and clears blue marks.
    pub fn start_scan(&mut self, range: Range) -> u64 {
        self.had_prior = self.list.n_items() > 0;
        self.scanned = range;
        self.generation += 1;
        let items = self.map_rows(|mut row| {
            if row.status == RowStatus::New {
                row.status = RowStatus::Alive;
            }
            row.changed = ChangedFields::default();
            row
        });
        let count = self.list.n_items();
        self.list.splice(0, count, &items);
        self.generation
    }

    /// Creates the row on first sight in this scan, or refreshes an existing one.
    pub fn host_alive(&mut self, ip: Ipv4Addr, ping_ms: Option<f64>) {
        let generation = self.generation;
        match self.find(ip) {
            Some((position, mut row)) => {
                row.last_seen = generation;
                if row.first_seen != generation {
                    row.status = RowStatus::Alive;
                }
                row.ping_ms = ping_ms;
                self.replace(position, row);
            }
            None => {
                let status = if self.had_prior {
                    RowStatus::New
                } else {
                    RowStatus::Alive
                };
                let row = Row {
                    ip,
                    hostname: None,
                    custom_name: None,
                    open_ports: Vec::new(),
                    ping_ms,
                    mac: None,
                    vendor: None,
                    status,
                    changed: ChangedFields::default(),
                    first_seen: generation,
                    last_seen: generation,
                };
                self.list.append(&BoxedAnyObject::new(row));
            }
        }
    }

    pub fn set_ports(&mut self, ip: Ipv4Addr, ports: Vec<u16>) {
        let generation = self.generation;
        self.update(ip, move |row| {
            if row.open_ports != ports {
                row.open_ports = ports;
                if row.first_seen != generation {
                    row.changed.ports = true;
                }
            }
        });
    }

    pub fn set_hostname(&mut self, ip: Ipv4Addr, hostname: Option<String>) {
        let generation = self.generation;
        self.update(ip, move |row| {
            if row.hostname != hostname {
                // A host that never had a name is not "changed" when one appears.
                if row.hostname.is_some() && row.first_seen != generation {
                    row.changed.hostname = true;
                }
                row.hostname = hostname;
            }
        });
    }

    /// Sets or clears the manual display name; never flags a cell change.
    pub fn set_custom_name(&mut self, ip: Ipv4Addr, name: Option<String>) {
        self.update(ip, move |row| {
            row.custom_name = name;
        });
    }

    pub fn set_mac(&mut self, ip: Ipv4Addr, mac: Option<String>, vendor: Option<String>) {
        let generation = self.generation;
        self.update(ip, move |row| {
            if row.mac != mac {
                row.mac = mac;
                if row.first_seen != generation {
                    row.changed.mac = true;
                }
            }
            if row.vendor != vendor {
                row.vendor = vendor;
                if row.first_seen != generation {
                    row.changed.vendor = true;
                }
            }
        });
    }

    /// Evaluates missing rows after a completed scan.
    ///
    /// Rows outside the scanned range are left untouched. Rows absent for the
    /// third consecutive completed scan are removed.
    pub fn finish_scan(&mut self, completed: bool) {
        if !completed {
            return;
        }
        let generation = self.generation;
        let had_prior = self.had_prior;
        let scanned = self.scanned;
        let mut kept: Vec<BoxedAnyObject> = Vec::with_capacity(self.list.n_items() as usize);
        for index in 0..self.list.n_items() {
            let Some(object) = self.list.item(index) else {
                continue;
            };
            let Ok(boxed) = object.downcast::<BoxedAnyObject>() else {
                continue;
            };
            let mut row = boxed.borrow::<Row>().clone();
            if row.ip < scanned.from || row.ip > scanned.to {
                kept.push(BoxedAnyObject::new(row));
                continue;
            }
            if row.last_seen != generation {
                let missed = generation.saturating_sub(row.last_seen);
                if missed >= 3 {
                    continue;
                }
                row.status = RowStatus::Missing;
            } else {
                row.status = if row.first_seen == generation && had_prior {
                    RowStatus::New
                } else {
                    RowStatus::Alive
                };
            }
            kept.push(BoxedAnyObject::new(row));
        }
        let count = self.list.n_items();
        self.list.splice(0, count, &kept);
    }

    /// Snapshot of all rows, in storage order.
    pub fn rows(&self) -> Vec<Row> {
        (0..self.list.n_items())
            .filter_map(|index| self.list.item(index))
            .filter_map(|object| object.downcast::<BoxedAnyObject>().ok())
            .map(|boxed| boxed.borrow::<Row>().clone())
            .collect()
    }

    fn update(&mut self, ip: Ipv4Addr, change: impl FnOnce(&mut Row)) {
        if let Some((position, mut row)) = self.find(ip) {
            change(&mut row);
            self.replace(position, row);
        }
    }

    fn find(&self, ip: Ipv4Addr) -> Option<(u32, Row)> {
        for index in 0..self.list.n_items() {
            let object = self.list.item(index)?;
            let boxed = object.downcast::<BoxedAnyObject>().ok()?;
            let row = boxed.borrow::<Row>();
            if row.ip == ip {
                return Some((index, row.clone()));
            }
        }
        None
    }

    fn replace(&self, position: u32, row: Row) {
        self.list.splice(position, 1, &[BoxedAnyObject::new(row)]);
    }

    fn map_rows(&self, map: impl FnMut(Row) -> Row) -> Vec<BoxedAnyObject> {
        self.rows()
            .into_iter()
            .map(map)
            .map(BoxedAnyObject::new)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range() -> Range {
        Range::new(Ipv4Addr::new(10, 0, 0, 1), Ipv4Addr::new(10, 0, 0, 254))
    }

    fn ip(last: u8) -> Ipv4Addr {
        Ipv4Addr::new(10, 0, 0, last)
    }

    fn statuses(results: &Results) -> Vec<(Ipv4Addr, RowStatus)> {
        results
            .rows()
            .into_iter()
            .map(|row| (row.ip, row.status))
            .collect()
    }

    #[test]
    fn first_scan_marks_alive_not_new() {
        let mut results = Results::new();
        results.start_scan(range());
        results.host_alive(ip(1), Some(1.0));
        results.finish_scan(true);
        assert_eq!(statuses(&results), vec![(ip(1), RowStatus::Alive)]);
    }

    #[test]
    fn new_hosts_after_first_scan_are_blue() {
        let mut results = Results::new();
        results.start_scan(range());
        results.host_alive(ip(1), Some(1.0));
        results.finish_scan(true);

        results.start_scan(range());
        results.host_alive(ip(1), Some(1.0));
        results.host_alive(ip(2), None);
        results.finish_scan(true);

        assert_eq!(
            statuses(&results),
            vec![(ip(1), RowStatus::Alive), (ip(2), RowStatus::New)]
        );
    }

    #[test]
    fn blue_clears_when_next_scan_starts() {
        let mut results = Results::new();
        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.finish_scan(true);
        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.host_alive(ip(2), None);
        results.finish_scan(true);
        assert_eq!(results.generation(), 2);

        results.start_scan(range());
        assert!(
            results
                .rows()
                .iter()
                .all(|row| row.status != RowStatus::New)
        );
    }

    #[test]
    fn missing_hosts_turn_red_and_are_removed_on_third_absence() {
        let mut results = Results::new();
        // scan 1: a and b alive
        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.host_alive(ip(2), None);
        results.finish_scan(true);

        // scan 2: only a
        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.finish_scan(true);
        assert_eq!(
            statuses(&results),
            vec![(ip(1), RowStatus::Alive), (ip(2), RowStatus::Missing)]
        );

        // scan 3: only a, still red
        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.finish_scan(true);
        assert!(
            results
                .rows()
                .iter()
                .any(|row| row.ip == ip(2) && row.status == RowStatus::Missing)
        );

        // scan 4: b absent for the third time, removed
        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.finish_scan(true);
        assert_eq!(results.rows().len(), 1);
        assert_eq!(results.rows()[0].ip, ip(1));
    }

    #[test]
    fn returning_host_turns_alive_again() {
        let mut results = Results::new();
        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.finish_scan(true);
        results.start_scan(range());
        results.finish_scan(true);
        assert_eq!(results.rows()[0].status, RowStatus::Missing);

        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.finish_scan(true);
        assert_eq!(results.rows()[0].status, RowStatus::Alive);
    }

    #[test]
    fn stopped_scan_never_marks_missing() {
        let mut results = Results::new();
        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.finish_scan(true);

        results.start_scan(range());
        results.host_alive(ip(2), None);
        results.finish_scan(false);

        let rows = results.rows();
        assert_eq!(rows[0].ip, ip(1));
        assert_eq!(rows[0].status, RowStatus::Alive);
        assert_eq!(rows[1].ip, ip(2));
        assert_eq!(rows[1].status, RowStatus::New);
    }

    #[test]
    fn rows_outside_scanned_range_are_untouched() {
        let mut results = Results::new();
        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.host_alive(ip(200), None);
        results.finish_scan(true);

        // Second scan only covers 10.0.0.1-10.0.0.100; .200 is not probed.
        let small = Range::new(ip(1), ip(100));
        results.start_scan(small);
        results.host_alive(ip(1), None);
        results.finish_scan(true);

        let row = results
            .rows()
            .into_iter()
            .find(|row| row.ip == ip(200))
            .unwrap();
        assert_eq!(row.status, RowStatus::Alive);

        // It has not been seen for three completed scans, but it is still outside the range.
        results.start_scan(small);
        results.host_alive(ip(1), None);
        results.finish_scan(true);
        results.start_scan(small);
        results.host_alive(ip(1), None);
        results.finish_scan(true);
        assert!(results.rows().iter().any(|row| row.ip == ip(200)));
    }

    #[test]
    fn field_changes_are_flagged_only_for_known_rows() {
        let mut results = Results::new();
        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.set_ports(ip(1), vec![22]);
        results.set_hostname(ip(1), Some("alpha".into()));
        results.set_mac(ip(1), Some("aa:bb:cc:dd:ee:ff".into()), Some("Acme".into()));
        results.finish_scan(true);
        assert_eq!(results.rows()[0].changed, ChangedFields::default());

        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.set_ports(ip(1), vec![22, 80]);
        results.set_hostname(ip(1), None);
        results.set_mac(ip(1), Some("aa:bb:cc:dd:ee:ff".into()), Some("Acme".into()));
        results.finish_scan(true);
        let row = results.rows()[0].clone();
        assert!(row.changed.ports);
        assert!(row.changed.hostname);
        assert!(!row.changed.mac);
        assert!(!row.changed.vendor);

        results.start_scan(range());
        assert_eq!(results.rows()[0].changed, ChangedFields::default());
    }

    #[test]
    fn hostname_rename_is_a_change() {
        let mut results = Results::new();
        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.set_hostname(ip(1), Some("alpha".into()));
        results.finish_scan(true);

        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.set_hostname(ip(1), Some("beta".into()));
        results.finish_scan(true);
        assert!(results.rows()[0].changed.hostname);
    }

    #[test]
    fn first_hostname_arrival_is_not_a_change() {
        let mut results = Results::new();
        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.finish_scan(true);

        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.set_hostname(ip(1), Some("alpha".into()));
        results.finish_scan(true);
        let row = results.rows()[0].clone();
        assert_eq!(row.hostname.as_deref(), Some("alpha"));
        assert!(!row.changed.hostname);
    }

    #[test]
    fn custom_name_survives_rescans() {
        let mut results = Results::new();
        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.set_mac(ip(1), Some("aa:bb:cc:dd:ee:ff".into()), None);
        results.set_custom_name(ip(1), Some("Office NAS".into()));
        results.finish_scan(true);

        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.finish_scan(true);
        let row = &results.rows()[0];
        assert_eq!(row.custom_name.as_deref(), Some("Office NAS"));
        assert!(!row.changed.hostname);

        results.start_scan(range());
        results.host_alive(ip(1), None);
        results.set_custom_name(ip(1), None);
        results.finish_scan(true);
        assert_eq!(results.rows()[0].custom_name, None);
    }

    #[test]
    fn field_updates_keep_row() {
        let mut results = Results::new();
        results.start_scan(range());
        results.host_alive(ip(1), Some(2.5));
        results.set_ports(ip(1), vec![22, 80]);
        results.set_hostname(ip(1), Some("alpha".into()));
        results.set_mac(
            ip(1),
            Some("aa:bb:cc:dd:ee:ff".into()),
            Some("Vendor".into()),
        );
        results.finish_scan(true);
        let row = &results.rows()[0];
        assert_eq!(row.open_ports, vec![22, 80]);
        assert_eq!(row.hostname.as_deref(), Some("alpha"));
        assert_eq!(row.mac.as_deref(), Some("aa:bb:cc:dd:ee:ff"));
        assert_eq!(row.vendor.as_deref(), Some("Vendor"));
        assert_eq!(row.ping_ms, Some(2.5));
    }
}
