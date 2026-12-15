//! A read-only hint can supply a noun, never an operation or a coordinate.
//! Every selection still needs an explicit verb and fresh native resolution.
use super::*;

pub(super) const CLARIFY: &str =
    "Several rows match. Say or type the exact name with its extension.";
pub(super) const EXPIRED: &str = "No recent matching guide. Ask me to show the row again.";
pub(super) const MISSING: &str = "No matching visible row. Check the exact name and extension.";
const LIFETIME: Duration = Duration::from_secs(30);

#[derive(Debug)]
pub(crate) struct Reference {
    window: WindowInfo,
    name: String,
    // Detect changed membership without persisting the neighboring labels.
    list_hash: u64,
    binding: u64,
    expires: Instant,
}

type Rows = [(String, Rect)];

fn list_hash(rows: &Rows) -> u64 {
    let mut names: Vec<_> = rows.iter().map(|(name, _)| name.as_str()).collect();
    names.sort_unstable();
    let mut digest = DefaultHasher::new();
    names.hash(&mut digest);
    digest.finish()
}

impl Reference {
    pub(super) fn new(
        window: &WindowInfo,
        name: &str,
        rows: &Rows,
        binding: u64,
        now: Instant,
    ) -> Self {
        Self {
            window: window.clone(),
            name: name.to_owned(),
            list_hash: list_hash(rows),
            binding,
            expires: now + LIFETIME,
        }
    }

    pub(super) fn matches_item(&self, key: u64, now: Instant) -> bool {
        self.binding == key && self.is_fresh(now)
    }

    pub(super) fn is_fresh(&self, now: Instant) -> bool {
        now < self.expires
    }

    pub(super) fn validate(&self, w: &WindowInfo, rows: &Rows, now: Instant) -> Answer<()> {
        if now >= self.expires || !same_target(w, &self.window) || list_hash(rows) != self.list_hash
        {
            return Err(EXPIRED);
        }
        Ok(())
    }
}

fn token_matches(name: &str, token: &str) -> bool {
    name.split(|c: char| !c.is_alphanumeric())
        .any(|word| word.eq_ignore_ascii_case(token))
}

pub(super) fn resolve(
    intent: &Intent,
    w: &WindowInfo,
    rows: &Rows,
    previous: Option<&Reference>,
    now: Instant,
) -> Answer<(String, Rect)> {
    if !w.is_focused {
        return Err(CHANGED);
    }
    let exact = match intent {
        Intent::Show(query) | Intent::Select(query) => match ordinal(query) {
            Some(n) => Some(rows.get(n).ok_or(MISSING)?.0.as_str()),
            None => Some(query.as_str()),
        },
        Intent::SelectGuided => {
            let r = previous.ok_or(EXPIRED)?;
            r.validate(w, rows, now)?;
            Some(r.name.as_str())
        }
        Intent::Correct(_) => None,
        _ => return Err(NO_MATCH),
    };
    let mut hits = rows.iter().filter(|(name, _)| match intent {
        Intent::Correct(token) => token_matches(name, token),
        _ => exact.is_some_and(|q| name.eq_ignore_ascii_case(q)),
    });
    let first = hits.next().ok_or(MISSING)?;
    if hits.next().is_some() {
        return Err(CLARIFY);
    }
    if first.0.len() > 192
        || first.0.trim().is_empty()
        || first
            .0
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        || !first.1.is_valid()
        || !first.1.intersects(w.bounds)
    {
        return Err(CHANGED);
    }
    Ok(first.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::assist::tests::target;
    fn list(names: &[&str]) -> Vec<(String, Rect)> {
        names
            .iter()
            .enumerate()
            .map(|(i, label)| {
                (
                    label.to_string(),
                    Rect {
                        x: -750.,
                        y: 65. + i as f64 * 24.,
                        width: 300.,
                        height: 22.,
                    },
                )
            })
            .collect()
    }
    #[test]
    fn correction_reads_current_order_and_needs_a_separate_verb() {
        let now = Instant::now();
        let w = target();
        let before = list(&["Amber Report", "Green Report", "Blue Report.txt"]);
        let after = list(&["Blue Report.txt", "Amber Report", "Green Report"]);
        let request = parse("Find the second report").unwrap();
        assert_eq!(
            resolve(&request, &w, &before, None, now),
            Ok(before[1].clone())
        );
        assert_eq!(
            resolve(&request, &w, &after, None, now),
            Ok(after[1].clone())
        );
        for phrase in [
            "Wait, the blue one.",
            "Actually, the blue one!",
            "the Blue one",
            "wait the blue one",
        ] {
            let correction = parse(phrase).unwrap();
            assert_eq!(correction, Intent::Correct("blue".into()));
            assert!(correction.guides_only());
            assert_eq!(
                resolve(&correction, &w, &after, None, now),
                Ok(after[0].clone())
            );
        }
        let r = Reference::new(&w, &after[0].0, &after, 8, now);
        let act = parse("Select it").unwrap();
        assert!(!act.guides_only());
        assert_eq!(
            resolve(&act, &w, &before, Some(&r), now),
            Ok(before[2].clone())
        );
    }

    #[test]
    fn ambiguous_and_partial_names_never_silently_choose_a_row() {
        let now = Instant::now();
        let w = target();
        let correction = parse("Wait, the blue one").unwrap();
        let rows = list(&["Blue Report.txt", "Blue Report.pdf", "Blueberry"]);
        assert_eq!(resolve(&correction, &w, &rows, None, now), Err(CLARIFY));
        assert_eq!(
            resolve(&correction, &w, &rows[2..], None, now),
            Err(MISSING)
        );
        assert_eq!(
            resolve(&parse("select Blue").unwrap(), &w, &rows, None, now),
            Err(MISSING)
        );
        assert_eq!(
            resolve(
                &parse("select Blue Report.txt").unwrap(),
                &w,
                &rows,
                None,
                now
            ),
            Ok(rows[0].clone())
        );
        let duplicate = list(&["Blue", "blue"]);
        assert_eq!(
            resolve(
                &parse("show me the first row").unwrap(),
                &w,
                &duplicate,
                None,
                now
            ),
            Err(CLARIFY)
        );
        for phrase in [
            "wait, don't select it",
            "wait, the blue one and send",
            "wait, stop",
            "no, select it",
            "wait select it",
        ] {
            assert!(!matches!(
                parse(phrase),
                Ok(Intent::SelectGuided | Intent::Select(_))
            ));
        }
    }

    #[test]
    fn pronouns_expire_on_time_stop_window_or_list_change() {
        let now = Instant::now();
        let w = target();
        let rows = list(&["Amber Report", "Blue Report"]);
        let r = Reference::new(&w, "Blue Report", &rows, 9, now);
        assert!(r.matches_item(9, now));
        assert!(!r.matches_item(8, now));
        assert!(!r.matches_item(9, now + LIFETIME));
        let act = parse("select it").unwrap();
        assert_eq!(resolve(&act, &w, &rows, None, now), Err(EXPIRED));
        assert_eq!(
            resolve(&act, &w, &rows, Some(&r), now + LIFETIME),
            Err(EXPIRED)
        );
        assert_eq!(resolve(&act, &w, &rows[1..], Some(&r), now), Err(EXPIRED));
        for changed in [
            WindowInfo {
                title: "Other".into(),
                ..w.clone()
            },
            WindowInfo {
                pid: 7,
                ..w.clone()
            },
            WindowInfo { id: 8, ..w.clone() },
        ] {
            assert_eq!(resolve(&act, &changed, &rows, Some(&r), now), Err(EXPIRED));
        }
        let mut s = Session::new();
        s.guided = Some(r);
        s.stop_all();
        assert!(s.guided.is_none());
    }
}
