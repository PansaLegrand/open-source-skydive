//! A large receipt spans OS credential slots. Write the inactive bank first,
//! verify its digest, then publish a single small manifest as the commit point.
use super::*;
pub(super) trait Store {
    fn read(&self) -> Answer<Option<Receipt>>;
    fn write(&self, row: &Receipt) -> Answer<()>;
}
pub(super) struct Native;
const PART: usize = 2400;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    bank: u8,
    parts: u8,
    digest: [u8; 32],
}

trait Slots {
    fn load(&self, key: Slot) -> Answer<Option<Vec<u8>>>;
    fn put(&self, key: Slot, value: &[u8]) -> Answer<()>;
    fn remove(&self, key: Slot);
}
impl Slots for Native {
    fn load(&self, key: Slot) -> Answer<Option<Vec<u8>>> {
        key.read()
    }
    fn put(&self, key: Slot, value: &[u8]) -> Answer<()> {
        key.save(value)
    }
    fn remove(&self, key: Slot) {
        let _ = key.remove();
    }
}
fn load_parts(store: &impl Slots, h: &Header) -> Answer<Vec<u8>> {
    if h.bank > 1 || h.parts == 0 {
        return Err(LOCKED);
    }
    let mut raw = Vec::new();
    for i in 0..h.parts {
        let part = store.load(Slot::JournalPart(h.bank, i))?.ok_or(LOCKED)?;
        if part.is_empty() || part.len() > PART {
            return Err(LOCKED);
        }
        raw.extend(part);
    }
    if <[u8; 32]>::from(Sha256::digest(&raw)) != h.digest {
        return Err(LOCKED);
    }
    Ok(raw)
}
// Only for migration. Never restore the old automatic round trip.
#[derive(Deserialize)]
struct Legacy {
    step: Movement,
    pair: Option<Second>,
    phase: Phase,
    #[serde(default)]
    history: Vec<(u64, bool)>,
}
#[derive(Deserialize)]
struct Second {
    other: Movement,
}
fn migrate(raw: &[u8]) -> Answer<Receipt> {
    let old: Legacy = serde_json::from_slice(raw).map_err(|_| LOCKED)?;
    let mut steps = vec![old.step];
    if let Some(extra) = old.pair {
        steps.push(extra.other);
    }
    Ok(Receipt {
        steps,
        phase: old.phase,
        history: old.history,
        restoring: old.phase == Phase::Restored,
    })
}
impl<T: Slots> Store for T {
    fn read(&self) -> Answer<Option<Receipt>> {
        let Some(bytes) = self.load(Slot::Journal)? else {
            return Ok(None);
        };
        let row = if let Ok(h) = serde_json::from_slice::<Header>(&bytes) {
            serde_json::from_slice(&load_parts(self, &h)?).map_err(|_| LOCKED)?
        } else {
            migrate(&bytes)?
        };
        row.validate()?;
        Ok(Some(row))
    }
    fn write(&self, row: &Receipt) -> Answer<()> {
        row.validate()?;
        let raw = serde_json::to_vec(row).map_err(|_| LOCKED)?;
        let old = self
            .load(Slot::Journal)?
            .and_then(|v| serde_json::from_slice::<Header>(&v).ok());
        let h = Header {
            bank: old.as_ref().map_or(0, |p| p.bank ^ 1),
            parts: raw.len().div_ceil(PART).try_into().map_err(|_| LOCKED)?,
            digest: Sha256::digest(&raw).into(),
        };
        for (i, chunk) in raw.chunks(PART).enumerate() {
            self.put(Slot::JournalPart(h.bank, i as u8), chunk)?;
        }
        load_parts(self, &h)?;
        self.put(Slot::Journal, &serde_json::to_vec(&h).map_err(|_| LOCKED)?)?;
        if let Some(previous) = old {
            for i in 0..previous.parts {
                self.remove(Slot::JournalPart(previous.bank, i));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
    };
    #[derive(Default)]
    struct Fake {
        slots: RefCell<HashMap<(u8, u8), Vec<u8>>>,
        fail: Cell<bool>,
    }
    fn key(s: Slot) -> (u8, u8) {
        match s {
            Slot::Journal => (2, 0),
            Slot::JournalPart(b, i) => (b, i),
            _ => panic!(),
        }
    }
    impl Slots for Fake {
        fn load(&self, k: Slot) -> Answer<Option<Vec<u8>>> {
            Ok(self.slots.borrow().get(&key(k)).cloned())
        }
        fn put(&self, k: Slot, v: &[u8]) -> Answer<()> {
            assert!(v.len() <= 2500);
            if self.fail.get() && matches!(k, Slot::Journal) {
                return Err(LOCKED);
            }
            self.slots.borrow_mut().insert(key(k), v.to_vec());
            Ok(())
        }
        fn remove(&self, k: Slot) {
            self.slots.borrow_mut().remove(&key(k));
        }
    }
    #[test]
    fn legacy_receipts_preserve_recovery_without_automatic_reversal() {
        let (_d, row) = super::super::tests::fixture(2);
        let a = serde_json::to_string(&row.steps[0]).unwrap();
        let b = serde_json::to_string(&row.steps[1]).unwrap();
        for (expected, raw) in [
            (1, format!(r#"{{"step":{a},"phase":"Pending"}}"#)),
            (
                2,
                format!(
                    r#"{{"step":{a},"phase":"Pending","pair":{{"other":{b},"roundtrip":true,"both":false}}}}"#
                ),
            ),
        ] {
            let store = Fake::default();
            store.put(Slot::Journal, raw.as_bytes()).unwrap();
            let prior = recover(&store).unwrap().unwrap();
            assert_eq!(prior.steps.len(), expected);
            assert_eq!(prior.phase, Phase::Refused);
            assert!(row.steps.iter().all(|s| s.from.exists() && !s.to.exists()));
        }
    }
    #[test]
    fn interrupted_large_publication_preserves_last_receipt_and_corruption_locks() {
        let (_d, mut receipt) = super::super::tests::fixture(32);
        let f = Fake::default();
        f.write(&receipt).unwrap();
        assert!(f.slots.borrow().len() > 2);
        f.fail.set(true);
        receipt.phase = Phase::Pending;
        assert!(f.write(&receipt).is_err());
        assert_eq!(f.read().unwrap().unwrap().phase, Phase::Refused);
        f.fail.set(false);
        f.write(&receipt).unwrap();
        assert_eq!(f.read().unwrap().unwrap().steps.len(), 32);
        f.slots.borrow_mut().get_mut(&(1, 0)).unwrap()[0] ^= 1;
        assert!(f.read().is_err());
    }
}
