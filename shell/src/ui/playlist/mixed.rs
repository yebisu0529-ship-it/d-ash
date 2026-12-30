// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The way through a list that plays in no order: which films have played, and which ones are still to come.

use super::Id;
use std::collections::{HashSet, VecDeque};

/// Good enough to mix films.
#[derive(Clone, Debug)]
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: i64) -> Dice {
        Dice(seed as u64 | 1)
    }

    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % count.max(1)
    }

    pub fn mix<T>(&mut self, items: &mut [T]) {
        for last in (1..items.len()).rev() {
            items.swap(last, self.below(last + 1));
        }
    }

    /// Every film once. The first one that can play is not the one that has just played, as long as there is another.
    pub fn round(&mut self, films: Vec<Id>, last: Option<Id>, good: impl Fn(Id) -> bool) -> VecDeque<Id> {
        let mut round = films;
        self.mix(&mut round);
        let playable: Vec<usize> = (0..round.len()).filter(|at| good(round[*at])).collect();
        if let [first, others @ ..] = &playable[..]
            && !others.is_empty()
            && Some(round[*first]) == last
        {
            round.swap(*first, others[self.below(others.len())]);
        }
        round.into()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Mixed {
    /// The films that have played, the last one at the end, also those of the rounds before.
    pub past: Vec<Id>,
    /// What is still to come in this round, the next one first.
    pub ahead: VecDeque<Id>,
}

impl Mixed {
    pub fn forget(&mut self, gone: &HashSet<Id>) {
        self.past.retain(|id| !gone.contains(id));
        self.ahead.retain(|id| !gone.contains(id));
    }

    /// New films get their turn somewhere among those that are still to come, whose order stays.
    pub fn join(&mut self, new: impl ExactSizeIterator<Item = Id>, dice: &mut Dice) {
        let mut is_new = vec![true; new.len()];
        is_new.resize(new.len() + self.ahead.len(), false);
        dice.mix(&mut is_new);
        let (mut new, mut old) = (new, std::mem::take(&mut self.ahead).into_iter());
        self.ahead =
            is_new.into_iter().filter_map(|is_new| if is_new { new.next() } else { old.next() }).collect();
    }

    /// These come next, in this order.
    pub fn put_first(&mut self, ids: &[Id]) {
        let first: HashSet<Id> = ids.iter().copied().collect();
        self.ahead.retain(|id| !first.contains(id));
        for id in ids.iter().rev() {
            self.ahead.push_front(*id);
        }
    }
}
