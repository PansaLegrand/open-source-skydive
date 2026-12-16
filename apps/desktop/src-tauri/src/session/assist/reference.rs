//! Bind one observed row to the exact file identity and visible list through review.
use super::*;
pub(super) const EXPIRED: &str = "The row or list changed. Ask again.";
type Rows = [(String, Rect)];
#[derive(Clone, Debug)]
pub(crate) struct Reference {
    window: WindowInfo,
    element_id: String,
    name: String,
    bounds: Rect,
    list_hash: u64,
    binding: u64,
    expires: Instant,
}

fn list_hash(rows: &Rows) -> u64 {
    let mut names: Vec<_> = rows.iter().map(|(name, _)| name.as_str()).collect();
    names.sort_unstable();
    let mut digest = DefaultHasher::new();
    names.hash(&mut digest);
    digest.finish()
}

impl Reference {
    pub(crate) fn capture(
        obs: &WindowObservation,
        id: &str,
        rows: &Rows,
        lookup: impl FnOnce(&WindowInfo, &str) -> Answer<(Rect, u64)>,
    ) -> Answer<Self> {
        let mut hits = obs.elements.iter().filter(|el| el.id == id);
        let target = hits.next().ok_or(EXPIRED)?;
        if !obs.semantic_available
            || hits.next().is_some()
            || target.role != "AXRow"
            || !target.enabled
            || !target.bounds.intersects(obs.window.bounds)
        {
            return Err(EXPIRED);
        }
        let (bounds, binding) = lookup(&obs.window, &target.label)?;
        if bounds != target.bounds || !unique(rows, &target.label, bounds) {
            return Err(EXPIRED);
        }
        Ok(Self {
            window: obs.window.clone(),
            element_id: id.into(),
            name: target.label.clone(),
            bounds,
            list_hash: list_hash(rows),
            binding,
            expires: Instant::now() + Duration::from_secs(30),
        })
    }
    /// Refresh only the ink. The dispatch reference retains its original
    /// element ID, bounds and deadline, even if the row has since moved.
    pub(crate) fn track(
        &self,
        w: &WindowInfo,
        mark: &mut OverlayMark,
        lookup: impl FnOnce(&WindowInfo, &str) -> Answer<native::TrackedRow>,
    ) -> Answer<()> {
        if !w.is_focused
            || !same_target(w, &self.window)
            || !self.is_fresh(Instant::now())
            || mark.window_id != w.id
            || mark.element_id.as_deref() != Some(self.element_id.as_str())
        {
            return Err(EXPIRED);
        }
        let row = lookup(w, &self.name)?;
        if !self.matches_item(row.binding, Instant::now())
            || !row.bounds.is_valid()
            || !row.bounds.intersects(w.bounds)
            || !unique(&row.visible, &self.name, row.bounds)
            || list_hash(&row.visible) != self.list_hash
        {
            return Err(EXPIRED);
        }
        mark.bounds = row.bounds;
        Ok(())
    }

    pub(crate) fn matches_prior(&self, prior: &Self) -> bool {
        same_target(&self.window, &prior.window)
            && prior.is_fresh(Instant::now())
            && self.name == prior.name
            && self.binding == prior.binding
            && self.list_hash == prior.list_hash
    }
    pub(super) fn matches_item(&self, key: u64, now: Instant) -> bool {
        self.binding == key && self.is_fresh(now)
    }
    pub(super) fn is_fresh(&self, now: Instant) -> bool {
        now < self.expires
    }
    pub(super) fn resolve(
        &self,
        id: &str,
        w: &WindowInfo,
        rows: &Rows,
        now: Instant,
    ) -> Answer<(String, Rect)> {
        if id != self.element_id
            || !w.is_focused
            || !same_target(w, &self.window)
            || w.bounds != self.window.bounds
            || !self.is_fresh(now)
            || self.list_hash != list_hash(rows)
            || !unique(rows, &self.name, self.bounds)
        {
            return Err(EXPIRED);
        }
        Ok((self.name.clone(), self.bounds))
    }
}
fn unique(rows: &Rows, name: &str, bounds: Rect) -> bool {
    let mut hits = rows
        .iter()
        .filter(|(label, _)| label.eq_ignore_ascii_case(name));
    hits.next().is_some_and(|(n, b)| n == name && *b == bounds) && hits.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mark(obs: &WindowObservation, id: &str) -> OverlayMark {
        let plan = Plan::GuideElement {
            element_id: id.into(),
            label: "Report".into(),
            instruction: "Look here.".into(),
        };
        build_marks(&plan, Some(obs), obs.revision, DEFAULT_INK)
            .0
            .remove(0)
    }

    #[test]
    fn reordered_guide_follows_the_item_without_moving_dispatch_authority() {
        let w = super::super::tests::target();
        let b = Rect {
            x: -700.,
            y: 100.,
            width: 200.,
            height: 22.,
        };
        let moved = Rect { y: 140., ..b };
        let obs = WindowObservation {
            window: w.clone(),
            revision: 1,
            captured_at_ms: 1,
            cursor: None,
            semantic_available: true,
            elements: vec![UiElement {
                id: "old-slot".into(),
                label: "Blue Report".into(),
                role: "AXRow".into(),
                enabled: true,
                value: None,
                bounds: b,
            }],
        };
        let original = vec![("Blue Report".into(), b), ("Green Report".into(), moved)];
        let mut reference =
            Reference::capture(&obs, "old-slot", &original, |_, _| Ok((b, 9))).unwrap();
        let mut ink = mark(&obs, "old-slot");
        let reordered = || native::TrackedRow {
            visible: vec![("Green Report".into(), b), ("Blue Report".into(), moved)],
            bounds: moved,
            binding: 9,
        };
        reference
            .track(&w, &mut ink, |_, name| {
                assert_eq!(name, "Blue Report");
                Ok(reordered())
            })
            .unwrap();
        assert_eq!(ink.bounds, moved);
        assert!(reference
            .resolve("old-slot", &w, &reordered().visible, Instant::now())
            .is_err());
        for mode in 0..8 {
            let mut row = reordered();
            let mut window = w.clone();
            let mut stale = ink.clone();
            match mode {
                0 => row.binding = 10,
                1 => row.visible[0].0 = "Red Report".into(),
                2 => row.visible.push(("Blue Report".into(), b)),
                3 => row.bounds = b,
                4 => window.title.push('!'),
                5 => window.is_focused = false,
                6 => stale.element_id = Some("other".into()),
                _ => reference.expires = Instant::now(),
            }
            assert!(reference
                .track(&window, &mut stale, |_, _| Ok(row))
                .is_err());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "Requires the disposable foreground Reports process from bench:m1:tracking"]
    fn foreground_reports_tracking() {
        let pid = std::env::var("SKY_TEST_REPORTS_PID")
            .unwrap()
            .parse::<u32>()
            .unwrap();
        assert!(
            native::capabilities().accessibility,
            "Existing Accessibility access required."
        );
        let w = native::list_windows()
            .into_iter()
            .find(|w| w.pid == pid && w.is_focused && w.app_name == "Skydive Reports")
            .expect("Expected the foreground Reports fixture.");
        let mut obs = Desktop.snapshot(Scope::from(&w), 1).unwrap();
        let visible = native::review_rows(&w).unwrap();
        let name = "Blue Report";
        let bounds = visible.iter().find(|r| r.0 == name).unwrap().1;
        let el = obs
            .elements
            .iter_mut()
            .find(|el| el.role == "AXRow" && el.bounds == bounds)
            .unwrap();
        el.label = name.into();
        let id = el.id.clone();
        let reference = Reference::capture(&obs, &id, &visible, native::review_row).unwrap();
        let mut ink = mark(&obs, &id);
        for phase in ["before", "after"] {
            let current = Desktop.resolve_window(Scope::from(&w)).unwrap();
            reference
                .track(&current, &mut ink, native::tracked_row)
                .unwrap();
            let b = ink.bounds;
            println!("tracking_{phase}={:?}", [b.x, b.y, b.width, b.height]);
            if phase == "before" {
                std::thread::sleep(Duration::from_secs(2));
            }
        }
        assert!(ink.bounds.y < bounds.y);
    }

    #[test]
    fn row_identity_cannot_drift_or_fall_back_to_a_word() {
        let w = super::super::tests::target();
        let b = Rect {
            x: -700.,
            y: 100.,
            width: 200.,
            height: 22.,
        };
        let obs = WindowObservation {
            window: w.clone(),
            revision: 1,
            captured_at_ms: 1,
            cursor: None,
            semantic_available: true,
            elements: vec![UiElement {
                id: "row-9".into(),
                label: "Blue Report".into(),
                role: "AXRow".into(),
                enabled: true,
                value: None,
                bounds: b,
            }],
        };
        let mut list = vec![("Blue Report".into(), b)];
        let capture =
            |binding| Reference::capture(&obs, "row-9", &list, |_, _| Ok((b, binding))).unwrap();
        let r = capture(9);
        assert!(!r.matches_prior(&capture(10)));
        assert!(r.matches_prior(&capture(9)));
        let now = Instant::now();
        assert!(r.resolve("row-9", &w, &list, now).is_ok());
        assert!(r.resolve("Blue", &w, &list, now).is_err());
        assert!(r.resolve("row-9", &w, &list, r.expires).is_err());
        assert!(r
            .resolve(
                "row-9",
                &WindowInfo {
                    pid: 111,
                    ..w.clone()
                },
                &list,
                now
            )
            .is_err());
        assert!(!r.matches_item(10, now));
        list[0].1.y += 10.;
        assert!(r.resolve("row-9", &w, &list, now).is_err());
        list.push(("Blue Report".into(), b));
        assert!(!unique(&list, "Blue Report", b));
    }
}
