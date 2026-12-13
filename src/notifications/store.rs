//! The notifications Windows currently holds, grouped by app.

use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq)]
pub struct NotifItem {
    pub id: u32,
    pub aumid: String,
    pub app: String,
    pub title: String,
    pub body: String,
    pub at_ms: i64,
}

#[derive(Default)]
pub struct NotifStore {
    pub items: Vec<NotifItem>,
}

impl NotifStore {
    /// Adds or refreshes an item; true when Windows had not shown it before.
    pub fn upsert(&mut self, n: NotifItem) -> bool {
        match self.items.iter_mut().find(|i| i.id == n.id) {
            Some(i) => {
                *i = n;
                false
            }
            None => {
                self.items.push(n);
                true
            }
        }
    }

    pub fn remove(&mut self, id: u32) {
        self.items.retain(|i| i.id != id);
    }

    /// Empties the list, returning the ids that were in it.
    pub fn clear(&mut self) -> Vec<u32> {
        self.items.drain(..).map(|i| i.id).collect()
    }

    /// Items per app, newest first; apps ordered by their newest item.
    pub fn grouped(&self) -> Vec<(String, Vec<&NotifItem>)> {
        let mut sorted: Vec<&NotifItem> = self.items.iter().collect();
        sorted.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then(b.id.cmp(&a.id)));
        let mut out: Vec<(String, Vec<&NotifItem>)> = Vec::new();
        for i in sorted {
            match out.iter_mut().find(|(app, _)| *app == i.app) {
                Some((_, v)) => v.push(i),
                None => out.push((i.app.clone(), vec![i])),
            }
        }
        out
    }

    /// Drops items Windows no longer has (dismissed elsewhere).
    pub fn sync(&mut self, current_ids: &HashSet<u32>) {
        self.items.retain(|i| current_ids.contains(&i.id));
    }

    /// The same, keeping up to `keep` of the dropped ones in `earlier`
    /// (newest first), in memory only. What the person dismissed here is
    /// gone for good; this is for what Windows let go by itself.
    pub fn sync_keeping(&mut self, current_ids: &HashSet<u32>, earlier: &mut Vec<NotifItem>, keep: usize) {
        let (stay, went): (Vec<NotifItem>, Vec<NotifItem>) = std::mem::take(&mut self.items).into_iter().partition(|i| current_ids.contains(&i.id));
        self.items = stay;
        if keep == 0 {
            earlier.clear();
            return;
        }
        for i in went {
            if !earlier.iter().any(|e| e.id == i.id) {
                earlier.push(i);
            }
        }
        earlier.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then(b.id.cmp(&a.id)));
        earlier.truncate(keep);
    }
}

/// Which notifications the tab lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Show {
    #[default]
    All,
    Unread,
}

/// What the tab lists, grouped by app: the apps put first come first, then
/// by their newest item, each app's items newest first. Only `show` and
/// what matches `query` (app, title or text, any case), and one of each:
/// the same text from the same app twice is shown once.
pub fn listed<'a>(items: &'a [NotifItem], read: &HashSet<u32>, show: Show, query: &str, first: &dyn Fn(&NotifItem) -> bool) -> Vec<(String, Vec<&'a NotifItem>)> {
    let q = query.trim().to_lowercase();
    let matches = |i: &NotifItem| q.is_empty() || [&i.app, &i.title, &i.body].iter().any(|s| s.to_lowercase().contains(&q));
    let mut sorted: Vec<&NotifItem> = items.iter().filter(|i| (show == Show::All || !read.contains(&i.id)) && matches(i)).collect();
    sorted.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then(b.id.cmp(&a.id)));
    let mut seen: HashSet<(&str, &str, &str)> = HashSet::new();
    sorted.retain(|i| seen.insert((i.app.as_str(), i.title.as_str(), i.body.as_str())));
    let mut out: Vec<(String, Vec<&NotifItem>)> = Vec::new();
    for i in sorted {
        match out.iter_mut().find(|(app, _)| *app == i.app) {
            Some((_, v)) => v.push(i),
            None => out.push((i.app.clone(), vec![i])),
        }
    }
    // Stable: within each kind, newest app first as above.
    out.sort_by_key(|(_, v)| !first(v[0]));
    out
}

/// The muted list with `app` added (unless it is already there).
pub fn muted_with(muted: &[String], app: &str) -> Vec<String> {
    let mut out = muted.to_vec();
    if !is_muted(app, muted) {
        out.push(app.to_string());
    }
    out
}

/// Whether notifications from `app` are muted (exact name, any case).
pub fn is_muted(app: &str, muted: &[String]) -> bool {
    muted.iter().any(|m| m.eq_ignore_ascii_case(app))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(id: u32, app: &str, at: i64) -> NotifItem {
        NotifItem { id, aumid: format!("{app}.id"), app: app.into(), title: format!("t{id}"), body: String::new(), at_ms: at }
    }

    #[test]
    fn upsert_reports_new_only_once() {
        let mut s = NotifStore::default();
        assert!(s.upsert(n(1, "Mail", 10)));
        assert!(!s.upsert(n(1, "Mail", 10)));
        assert_eq!(s.items.len(), 1);
    }

    #[test]
    fn grouped_orders_apps_by_newest() {
        let mut s = NotifStore::default();
        for x in [n(1, "Mail", 10), n(2, "Chat", 30), n(3, "Mail", 20)] {
            s.upsert(x);
        }
        let g = s.grouped();
        assert_eq!(g.iter().map(|(a, _)| a.as_str()).collect::<Vec<_>>(), ["Chat", "Mail"]);
        assert_eq!(g[1].1.iter().map(|i| i.id).collect::<Vec<_>>(), [3, 1]);
    }

    #[test]
    fn sync_drops_missing() {
        let mut s = NotifStore::default();
        s.upsert(n(1, "Mail", 10));
        s.upsert(n(2, "Mail", 20));
        s.sync(&HashSet::from([2]));
        assert_eq!(s.items.iter().map(|i| i.id).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn what_windows_lets_go_is_kept_for_a_while_but_never_beyond_the_limit() {
        let mut s = NotifStore::default();
        for x in [n(1, "Mail", 10), n(2, "Chat", 20), n(3, "Mail", 30)] {
            s.upsert(x);
        }
        let mut earlier = Vec::new();
        s.sync_keeping(&HashSet::from([3]), &mut earlier, 50);
        assert_eq!(earlier.iter().map(|i| i.id).collect::<Vec<_>>(), [2, 1], "newest first");
        s.sync_keeping(&HashSet::new(), &mut earlier, 2);
        assert_eq!(earlier.iter().map(|i| i.id).collect::<Vec<_>>(), [3, 2], "only the newest two");
        s.sync_keeping(&HashSet::new(), &mut earlier, 0);
        assert!(earlier.is_empty(), "history off: nothing kept");
    }

    #[test]
    fn the_list_filters_searches_dedupes_and_puts_chosen_apps_first() {
        let mut items = vec![n(1, "Mail", 10), n(2, "Chat", 30), n(3, "Mail", 20), n(4, "Teams", 40)];
        items[0].body = "Invoice for May".into();
        items.push(NotifItem { id: 5, ..items[1].clone() });
        let none = |_: &NotifItem| false;
        let all = listed(&items, &HashSet::new(), Show::All, "", &none);
        assert_eq!(all.iter().map(|(a, _)| a.as_str()).collect::<Vec<_>>(), ["Teams", "Chat", "Mail"]);
        assert_eq!(all[1].1.len(), 1, "the same message twice shows once");
        let unread = listed(&items, &HashSet::from([4, 2, 5]), Show::Unread, "", &none);
        assert_eq!(unread.iter().map(|(a, _)| a.as_str()).collect::<Vec<_>>(), ["Mail"]);
        let found = listed(&items, &HashSet::new(), Show::All, "invoice", &none);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1[0].id, 1);
        let mail_first = listed(&items, &HashSet::new(), Show::All, "", &|i: &NotifItem| i.app == "Mail");
        assert_eq!(mail_first[0].0, "Mail");
    }

    #[test]
    fn clear_returns_every_id() {
        let mut s = NotifStore::default();
        s.upsert(n(1, "Mail", 10));
        s.upsert(n(2, "Chat", 20));
        let mut ids = s.clear();
        ids.sort();
        assert_eq!(ids, [1, 2]);
        assert!(s.items.is_empty());
    }

    #[test]
    fn muting_adds_an_app_once() {
        let m = muted_with(&["Mail".to_string()], "mail");
        assert_eq!(m, ["Mail"]);
        assert_eq!(muted_with(&m, "Teams"), ["Mail", "Teams"]);
    }

    #[test]
    fn muted_match_is_case_insensitive() {
        let muted = ["WhatsApp".to_string()];
        assert!(is_muted("whatsapp", &muted));
        assert!(!is_muted("WhatsApp Beta", &muted));
    }
}
