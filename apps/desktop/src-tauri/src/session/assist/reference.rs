//! Bind one observed row to the exact file identity and visible list through review.
use super::*;
pub(super) const EXPIRED: &str = "The row or list changed. Ask again.";
type Rows = [(String, Rect)];
#[derive(Debug)]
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
