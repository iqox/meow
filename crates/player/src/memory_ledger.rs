use std::cmp::Reverse;
use std::collections::BTreeMap;

use crate::data::{
    Change, ChangeAnswer, DataError, DataValue, Edit, Ledger, LedgerError, Owner, ReadAnswer,
    Standing, StoredValue,
};

#[derive(Debug, Default)]
pub struct MemoryLedger {
    revision: u64,
    keys: BTreeMap<String, BTreeMap<Owner, KeptValue>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeptValue {
    pub stored: StoredValue,
    pub ranked_name: Option<String>,
}

impl MemoryLedger {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn put(&mut self, owner: Owner, key: &str, value: DataValue, ranked_name: Option<String>) {
        self.revision += 1;
        let stored = StoredValue {
            value,
            revision: self.revision,
        };
        let kept = KeptValue {
            stored,
            ranked_name,
        };
        self.keys
            .entry(key.to_owned())
            .or_default()
            .insert(owner, kept);
    }

    pub fn values_of(&self, key: &str) -> impl Iterator<Item = (&Owner, &KeptValue)> {
        self.keys.get(key).into_iter().flatten()
    }

    fn stored(&self, owner: &Owner, key: &str) -> Option<StoredValue> {
        let kept = self.keys.get(key)?.get(owner)?;
        Some(kept.stored.clone())
    }

    fn keep(&mut self, edit: Edit) {
        let Some(stored) = edit.after else {
            if let Some(owners) = self.keys.get_mut(&edit.key) {
                owners.remove(&edit.owner);
            }
            return;
        };
        let owners = self.keys.entry(edit.key).or_default();
        let known = owners.remove(&edit.owner);
        let known = known.and_then(|kept| kept.ranked_name);
        let is_ranked = edit.is_ranked || known.is_some();
        let ranked_name = is_ranked.then(|| edit.player_name.or(known).unwrap_or_default());
        let kept = KeptValue {
            stored,
            ranked_name,
        };
        owners.insert(edit.owner, kept);
    }
}

impl Ledger for MemoryLedger {
    fn read(&mut self, wanted: &[(Owner, String)]) -> Result<Vec<ReadAnswer>, LedgerError> {
        let read = |(owner, key): &(Owner, String)| Ok(self.stored(owner, key));
        Ok(wanted.iter().map(read).collect())
    }

    fn change(&mut self, changes: &[Change]) -> Result<Vec<ChangeAnswer>, LedgerError> {
        let change = |change: &Change| {
            self.revision += 1;
            let read = |owner: &Owner, key: &str| Ok::<_, DataError>(self.stored(owner, key));
            let applied = change.apply(self.revision, read)?;
            for edit in applied.edits {
                self.keep(edit);
            }
            Ok(applied.totals)
        };
        Ok(changes.iter().map(change).collect())
    }

    fn top(&mut self, key: &str, count: u8) -> Result<Vec<Standing>, LedgerError> {
        let ranked = self
            .values_of(key)
            .filter_map(|(owner, kept)| match kept.stored.value {
                DataValue::Number(value) => {
                    Some((Reverse(value), owner, kept.ranked_name.as_ref()?))
                }
                _ => None,
            });
        let mut ranked: Vec<_> = ranked.collect();
        let count = usize::from(count);
        if count < ranked.len() {
            ranked.select_nth_unstable(count);
            ranked.truncate(count);
        }
        ranked.sort_unstable();
        let standings = ranked
            .into_iter()
            .map(|(Reverse(value), owner, name)| Standing {
                owner: owner.clone(),
                name: name.clone(),
                value,
            });
        Ok(standings.collect())
    }
}
