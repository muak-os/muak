//! Journal entries, journal sinks and the in-memory journal.

use alloc::rc::Rc;
use core::cell::RefCell;
use core::time::Duration;

use reconcile_core::key::Key;
use reconcile_core::meta::Generation;

use crate::effects::EffectSummary;
use crate::outcome::Outcome;
use crate::stages::ActionSummary;

/// Identifier of one reconcile run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReconcileId(u64);

impl ReconcileId {
    /// Wraps a raw reconcile identifier.
    #[must_use = "the identifier must be stored or used"]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the raw identifier value.
    #[must_use = "callers need the raw value"]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// One reconcile run as seen by a journal sink.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JournalEntry<'a> {
    /// Identifier of the run.
    pub reconcile_id: ReconcileId,
    /// Name of the controller that ran.
    pub controller: &'static str,
    /// Key that was reconciled.
    pub key: Key,
    /// Generation read at the start of the run.
    pub generation: Generation,
    /// Generation the status describes.
    pub observed_generation: Generation,
    /// Outcome of the run.
    pub outcome: Outcome,
    /// Time the run took.
    pub duration: Duration,
    /// Actions applied by the run.
    pub actions: &'a [ActionSummary],
    /// Effects requested by the run.
    pub effects: &'a [EffectSummary],
}

/// Destination that persists reconcile journal entries.
pub trait JournalSink {
    /// Records one journal entry.
    fn record(&mut self, entry: JournalEntry<'_>);
}

/// Owned journal entry stored after a reconcile run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JournalRecord {
    /// Identifier of the run.
    pub reconcile_id: ReconcileId,
    /// Name of the controller that ran.
    pub controller: &'static str,
    /// Key that was reconciled.
    pub key: Key,
    /// Generation read at the start of the run.
    pub generation: Generation,
    /// Generation the status describes.
    pub observed_generation: Generation,
    /// Outcome of the run.
    pub outcome: Outcome,
    /// Time the run took.
    pub duration: Duration,
    /// Actions applied by the run.
    pub actions: Vec<ActionSummary>,
    /// Effects requested by the run.
    pub effects: Vec<EffectSummary>,
}

impl JournalRecord {
    /// Builds an owned record from a borrowed journal entry.
    #[must_use = "the record must be stored or used"]
    pub fn from_entry(entry: &JournalEntry<'_>) -> Self {
        Self {
            reconcile_id: entry.reconcile_id,
            controller: entry.controller,
            key: entry.key,
            generation: entry.generation,
            observed_generation: entry.observed_generation,
            outcome: entry.outcome,
            duration: entry.duration,
            actions: entry.actions.to_vec(),
            effects: entry.effects.to_vec(),
        }
    }
}

/// Journal sink that keeps every record in memory.
#[derive(Clone, Debug, Default)]
pub struct InMemoryJournal {
    records: Rc<RefCell<Vec<JournalRecord>>>,
}

impl InMemoryJournal {
    /// Builds an empty in-memory journal.
    #[must_use = "the journal must be stored or used"]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the number of stored records.
    #[must_use = "the caller needs the count"]
    pub fn len(&self) -> usize {
        self.records.borrow().len()
    }

    /// Returns whether no record is stored.
    #[must_use = "the caller needs the emptiness answer"]
    pub fn is_empty(&self) -> bool {
        self.records.borrow().is_empty()
    }

    /// Returns a copy of every stored record.
    #[must_use = "the records must be inspected or used"]
    pub fn records(&self) -> Vec<JournalRecord> {
        self.records.borrow().clone()
    }

    /// Returns a copy of the most recent record.
    #[must_use = "the record must be inspected or used"]
    pub fn last(&self) -> Option<JournalRecord> {
        self.records.borrow().last().cloned()
    }
}

impl JournalSink for InMemoryJournal {
    fn record(&mut self, entry: JournalEntry<'_>) {
        self.records
            .borrow_mut()
            .push(JournalRecord::from_entry(&entry));
    }
}
