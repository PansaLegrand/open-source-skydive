//! Match observed row geometry to native file evidence. Paths never enter the
//! observation. Reordering may move ink, but it must retire a dispatch preview.
use crate::{Rect, UiElement, WindowInfo};
use std::hash::{BuildHasher, RandomState};
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub name: String,
    pub bounds: Rect,
    pub binding: u64,
    pub selected: bool,
}

fn opaque(w: &WindowInfo, binding: u64) -> String {
    static KEY: OnceLock<RandomState> = OnceLock::new();
    format!(
        "file:{:016x}",
        KEY.get_or_init(RandomState::new)
            .hash_one((w.id, w.pid, binding))
    )
}

impl Row {
    pub fn element(&self, w: &WindowInfo) -> UiElement {
        UiElement {
            id: opaque(w, self.binding),
            label: self.name.clone(),
            role: "AXRow".into(),
            enabled: true,
            value: None,
            bounds: self.bounds,
        }
    }
    pub fn same(&self, other: &Self) -> bool {
        self.binding == other.binding && self.name == other.name && self.bounds == other.bounds
    }
}
pub(crate) fn matches(w: &WindowInfo, id: &str, binding: u64) -> bool {
    opaque(w, binding) == id
}

pub(crate) fn valid(rows: &[Row]) -> bool {
    (1..=128).contains(&rows.len())
        && rows.iter().enumerate().all(|(i, row)| {
            row.binding != 0
                && row.bounds.is_valid()
                && !row.name.trim().is_empty()
                && row.name.len() <= 192
                && !row.name.chars().any(|c| {
                    c.is_control()
                        || matches!(c,'/'|'\\'|':'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                })
                && rows[..i].iter().all(|a| {
                    a.binding != row.binding
                        && a.name.to_lowercase() != row.name.to_lowercase()
                        && a.bounds != row.bounds
                })
        })
}
pub(crate) fn preflight(rows: &[Row], target: &Row) -> Option<usize> {
    if !valid(rows) || rows.iter().filter(|r| r.selected).count() > 1 {
        return None;
    }
    rows.iter().position(|r| r.same(target) && !r.selected)
}
pub(crate) fn verified(rows: &[Row], target: &Row, selected: &[u64]) -> bool {
    if !valid(rows) || selected != [target.binding] {
        return false;
    }
    let mut hits = rows.iter().filter(|r| r.selected);
    hits.next().is_some_and(|r| r.same(target)) && hits.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(binding: u64, name: &str) -> Row {
        Row {
            binding,
            name: name.into(),
            bounds: Rect {
                x: 10.,
                y: 30. * binding as f64,
                width: 200.,
                height: 24.,
            },
            selected: false,
        }
    }
    #[test]
    fn moving_the_same_file_keeps_its_opaque_reference_but_retires_dispatch() {
        let mut blue = row(9, "Résumé.txt");
        let before = blue.clone();
        let w = WindowInfo {
            id: 1,
            pid: 7,
            title: "Trial".into(),
            app_name: "Explorer".into(),
            is_focused: true,
            bounds: blue.bounds,
        };
        let label = blue.element(&w);
        assert_eq!(label.value, None);
        assert_eq!(preflight(&[blue.clone()], &before), Some(0));
        blue.bounds.y += 50.;
        assert!(matches(&w, &label.id, blue.binding));
        assert_eq!(preflight(&[blue], &before), None);
        assert!(!matches(&w, &label.id, 10));
        assert!(!matches(&WindowInfo { id: 3, ..w }, &label.id, 9));
    }
    #[test]
    fn duplicate_or_replaced_rows_and_wrong_readback_fail() {
        let target = row(1, "Blue");
        assert!(!valid(&[target.clone(), row(2, "blue")]));
        let mut other = row(2, "Red");
        other.bounds = target.bounds;
        assert!(!valid(&[target.clone(), other]));
        let mut rows = [target.clone(), row(2, "Red")];
        rows[0].selected = true;
        assert!(verified(&rows, &target, &[1]));
        for sel in [&[][..], &[2], &[1, 2]] {
            assert!(!verified(&rows, &target, sel));
        }
        rows[1].selected = true;
        assert!(!verified(&rows, &target, &[1]));
        assert_eq!(preflight(&rows, &row(2, "Red")), None);
        rows[1].selected = false;
        rows[0].binding = 3;
        assert!(!verified(&rows, &target, &[1]));
    }
}
