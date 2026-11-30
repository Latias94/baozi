use std::collections::{HashMap, hash_map::Entry};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{BinaryReader, ReadControls};
use crate::util::alloc::try_reserve_map;
use crate::{ImportError, ImportLimits};

#[derive(Clone, Debug)]
pub(super) struct ChargeScope(Arc<Mutex<Option<Charges>>>);

impl ChargeScope {
    fn lock(&self) -> MutexGuard<'_, Option<Charges>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Transaction {
    scope: ChargeScope,
}

impl Transaction {
    fn new() -> Self {
        Self {
            scope: ChargeScope(Arc::new(Mutex::new(Some(Charges::default())))),
        }
    }

    fn finish(self, parent: Option<&ChargeScope>) -> Result<(), ImportError> {
        let charges = self.scope.lock().take().expect("transaction is open");
        if let Some(parent) = parent {
            parent
                .lock()
                .as_mut()
                .ok_or_else(closed_scope)?
                .merge(charges)
        } else {
            charges.commit();
            Ok(())
        }
    }
}

impl Drop for Transaction {
    fn drop(&mut self) {
        self.scope.lock().take();
    }
}

fn closed_scope() -> ImportError {
    ImportError::invalid_data("binary read transaction is no longer active")
}

#[derive(Debug, Default)]
struct Charges {
    first: Option<Charge>,
    additional: HashMap<usize, Charge>,
}

impl Charges {
    fn contains(&self, key: usize) -> bool {
        self.first
            .as_ref()
            .is_some_and(|charge| charge.key() == key)
            || self.additional.contains_key(&key)
    }

    fn reserve(
        &mut self,
        controls: &Arc<ReadControls>,
        resource: &'static str,
        bytes: u64,
    ) -> Result<(), ImportError> {
        if bytes == 0 {
            return Ok(());
        }
        if self.first.is_some() && !self.contains(Arc::as_ptr(controls) as usize) {
            try_reserve_map(&mut self.additional, 1, "binary charge groups")?;
        }
        controls.budget.reserve(resource, bytes)?.commit();
        self.insert(Charge {
            controls: Arc::clone(controls),
            bytes,
        });
        Ok(())
    }

    fn insert(&mut self, charge: Charge) {
        let key = charge.key();
        match &mut self.first {
            None => self.first = Some(charge),
            Some(first) if first.key() == key => first.merge(charge),
            Some(_) => match self.additional.entry(key) {
                Entry::Occupied(mut entry) => {
                    entry.get_mut().merge(charge);
                }
                Entry::Vacant(entry) => {
                    entry.insert(charge);
                }
            },
        }
    }

    fn merge(&mut self, child: Self) -> Result<(), ImportError> {
        if self.first.is_none() {
            *self = child;
        } else {
            let new_groups = child
                .first
                .iter()
                .chain(child.additional.values())
                .filter(|charge| !self.contains(charge.key()))
                .count();
            try_reserve_map(&mut self.additional, new_groups, "binary charge groups")?;
            for charge in child
                .first
                .into_iter()
                .chain(child.additional.into_values())
            {
                self.insert(charge);
            }
        }
        Ok(())
    }

    fn commit(self) {
        for charge in self.first.into_iter().chain(self.additional.into_values()) {
            charge.commit();
        }
    }
}

#[derive(Debug)]
struct Charge {
    controls: Arc<ReadControls>,
    bytes: u64,
}

impl Charge {
    fn key(&self) -> usize {
        Arc::as_ptr(&self.controls) as usize
    }

    fn merge(&mut self, mut child: Charge) {
        self.bytes += std::mem::take(&mut child.bytes);
    }

    fn commit(mut self) {
        self.bytes = 0;
    }
}

impl Drop for Charge {
    fn drop(&mut self) {
        self.controls.budget.release(self.bytes);
    }
}

impl BinaryReader<'_> {
    pub(super) fn transact<T>(
        &mut self,
        controls: Option<Arc<ReadControls>>,
        read: impl FnOnce(&mut Self) -> Result<T, ImportError>,
    ) -> Result<T, ImportError> {
        let controls = controls.unwrap_or_else(|| Arc::clone(self.controls()));
        crate::control::check_cancelled(&controls.cancel)?;
        let parent = self.charges.as_ref().filter(|scope| scope.lock().is_some());
        let transaction = Transaction::new();
        let mut reader = Self {
            controls: Some(Arc::clone(&controls)),
            charges: Some(transaction.scope.clone()),
            ..self.clone()
        };
        let value = read(&mut reader)?;
        crate::control::check_cancelled(&controls.cancel)?;
        if !reader
            .charges
            .as_ref()
            .is_some_and(|scope| Arc::ptr_eq(&scope.0, &transaction.scope.0))
            || !reader
                .controls
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(active, &controls))
            || !std::ptr::eq(reader.bytes, self.bytes)
            || reader.start != self.start
            || reader.position < self.position
        {
            return Err(ImportError::invalid_data(
                "binary decoder replaced or rewound its reader",
            ));
        }
        transaction.finish(parent)?;
        self.position = reader.position;
        Ok(value)
    }

    pub(super) fn reserve_bytes(
        &self,
        resource: &'static str,
        bytes: u64,
    ) -> Result<(), ImportError> {
        let controls = self.controls.as_ref().expect("transaction controls");
        self.charges
            .as_ref()
            .expect("transaction charge scope")
            .lock()
            .as_mut()
            .ok_or_else(closed_scope)?
            .reserve(controls, resource, bytes)
    }

    pub(super) fn enter_depth(&mut self) -> Result<(), ImportError> {
        let depth = self.depth.saturating_add(1);
        let maximum = self
            .max_depth
            .unwrap_or_else(|| ImportLimits::default().max_depth);
        ImportLimits::check_count("binary nesting depth", depth, maximum)?;
        self.depth = depth;
        Ok(())
    }
}
