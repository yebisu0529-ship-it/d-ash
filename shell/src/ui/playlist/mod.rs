// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The films that were opened together: their order, which one plays, and which one follows. Nothing here knows how
//! the list looks or where the files are.
//!
//! A list can hold a hundred thousand films. What is asked with every drawing, and what is learnt about a few films at a
//! time, therefore never goes through all of them.

mod mixed;
#[cfg(test)]
mod tests;

use crate::elsewhere;
use crate::folder::AsInExplorer;
use crate::place::Place;
use mixed::{Dice, Mixed};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Stays with a film while the list around it changes. No other film ever gets it.
pub type Id = u32;

#[derive(Clone, Debug, PartialEq)]
pub struct Film {
    pub place: Place,
    /// From a playlist file or a web page.
    pub title: Option<String>,
    pub length_ns: Option<i64>,
    /// When the file was changed last, in seconds of Unix time.
    pub changed: u64,
    /// Somebody has looked for it in vain.
    pub missing: bool,
    /// A playlist file has named it on another computer, and it has not been open yet. Until then nobody asks about it
    /// (see [`crate::elsewhere`]).
    pub unvisited: bool,
}

impl Film {
    pub fn new(place: Place) -> Film {
        Film { place, title: None, length_ns: None, changed: 0, missing: false, unvisited: false }
    }

    /// The other computer on which it is.
    pub fn server(&self) -> Option<String> {
        self.place.file().and_then(elsewhere::server_of)
    }

    /// What the list calls it.
    pub fn name(&self) -> String {
        self.title.clone().unwrap_or_else(|| self.place.title())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    No,
    Film,
    List,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
    Name,
    Folder,
    Date,
    Length,
}

/// Where playing is, in the order of the list.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Present {
    Nothing,
    Film(Id),
    /// The film that plays was taken out of the list. This one follows, or none when it was the last one.
    Before(Option<Id>),
}

/// In [`Playlist::places`]: the film has left the list.
const GONE: u32 = u32::MAX;

#[derive(Clone, Debug)]
pub struct Playlist {
    films: Vec<(Id, Film)>,
    /// Where every film stands in `films`, by its id.
    places: Vec<u32>,
    /// The films of every file, by [`Place::key`]. A list can hold the same file several times.
    of_file: HashMap<String, Vec<Id>>,
    /// The sum of all lengths that are known, and how many are not.
    length_ns: i128,
    without_length: usize,
    present: Present,
    pub repeat: Repeat,
    /// The way through the list while its order is mixed.
    mixed: Option<Mixed>,
    /// Films that did not open since one did.
    failed: HashSet<Id>,
    /// Other computers that the viewer has chosen. The list goes there by itself.
    chosen: HashSet<String>,
    has_played: bool,
    edition: u64,
    members: u64,
    dice: Dice,
}

impl Playlist {
    pub fn new(seed: i64) -> Playlist {
        Playlist {
            films: Vec::new(),
            // Ids begin at 1.
            places: vec![GONE],
            of_file: HashMap::new(),
            length_ns: 0,
            without_length: 0,
            present: Present::Nothing,
            repeat: Repeat::No,
            mixed: None,
            failed: HashSet::new(),
            chosen: HashSet::new(),
            has_played: false,
            edition: 0,
            members: 0,
            dice: Dice::new(seed),
        }
    }

    pub fn films(&self) -> &[(Id, Film)] {
        &self.films
    }

    pub fn len(&self) -> usize {
        self.films.len()
    }

    pub fn get(&self, id: Id) -> Option<&Film> {
        self.index_of(id).map(|at| &self.films[at].1)
    }

    pub fn index_of(&self, id: Id) -> Option<usize> {
        self.places.get(id as usize).filter(|place| **place != GONE).map(|place| *place as usize)
    }

    /// The film that plays, as long as it is in the list.
    pub fn present(&self) -> Option<Id> {
        match self.present {
            Present::Film(id) => Some(id),
            _ => None,
        }
    }

    /// Nothing is in the list but the film that plays. Then its folder takes the place of a list.
    pub fn is_alone(&self) -> bool {
        self.films.len() == 1 && self.present() == Some(self.films[0].0)
    }

    /// Whether any film of this list has played.
    pub fn has_played(&self) -> bool {
        self.has_played
    }

    /// Another number after every change of what a playlist file would hold.
    pub fn edition(&self) -> u64 {
        self.edition
    }

    /// Another number whenever films come or go.
    pub fn members(&self) -> u64 {
        self.members
    }

    // What is known about the films.

    /// How long all films take, when every length is known.
    pub fn length_ns(&self) -> Option<i64> {
        (self.without_length == 0).then(|| i64::try_from(self.length_ns).unwrap_or(i64::MAX))
    }

    pub fn set_length(&mut self, id: Id, length_ns: i64) {
        let Some(at) = self.index_of(id) else { return };
        match self.films[at].1.length_ns.replace(length_ns) {
            Some(before) if before == length_ns => return,
            Some(before) => self.length_ns -= before as i128,
            None => self.without_length -= 1,
        }
        self.length_ns += length_ns as i128;
        self.edition += 1;
    }

    /// Somebody has found out how long some films are.
    pub fn note_lengths(&mut self, lengths: &[(Place, i64)]) {
        for (place, length_ns) in lengths {
            for id in self.of_file.get(&place.key()).cloned().unwrap_or_default() {
                if self.get(id).is_some_and(|film| film.length_ns.is_none()) {
                    self.set_length(id, *length_ns);
                }
            }
        }
    }

    pub fn set_title(&mut self, id: Id, title: String) {
        if let Some(at) = self.index_of(id) {
            self.films[at].1.title = Some(title);
            self.edition += 1;
        }
    }

    /// Nobody can find this film.
    pub fn lose(&mut self, id: Id) {
        if let Some(at) = self.index_of(id) {
            self.films[at].1.missing = true;
        }
    }

    // What is in the list.

    /// Begin a new list with the film at `first`. Returns its films.
    pub fn replace(&mut self, films: Vec<Film>, first: usize) -> Range<Id> {
        for (id, _) in self.films.drain(..) {
            self.places[id as usize] = GONE;
        }
        self.of_file.clear();
        self.failed.clear();
        (self.length_ns, self.without_length) = (0, 0);
        (self.present, self.has_played) = (Present::Nothing, false);
        if let Some(mixed) = &mut self.mixed {
            *mixed = Mixed::default();
        }
        self.edition += 1;
        self.members += 1;
        let all = self.insert(0, films);
        if let Some(first) = all.clone().nth(first).or(all.clone().next()) {
            self.pick(first);
        }
        all
    }

    /// More films were given together with the one that plays, which is the first of these.
    pub fn replace_around_present(&mut self, films: Vec<Film>) -> Range<Id> {
        let has_played = self.has_played;
        let all = self.replace(films, 0);
        self.has_played = has_played;
        self.visit();
        all
    }

    /// Put films before the one at `at`, or behind the last one. Returns them.
    pub fn insert(&mut self, at: usize, films: Vec<Film>) -> Range<Id> {
        let at = at.min(self.films.len());
        let first = self.places.len() as Id;
        let new = first..first + films.len() as Id;
        if films.is_empty() {
            return new;
        }
        self.places.resize(new.end as usize, GONE);
        for (id, film) in new.clone().zip(&films) {
            self.of_file.entry(film.place.key()).or_default().push(id);
            self.length_ns += film.length_ns.unwrap_or(0) as i128;
            self.without_length += film.length_ns.is_none() as usize;
        }
        if let Some(mixed) = &mut self.mixed {
            mixed.join(new.clone(), &mut self.dice);
        }
        // What was to come after the last film comes now.
        if self.present == Present::Before(None) && at == self.films.len() {
            self.present = Present::Before(Some(first));
        }
        self.films.splice(at..at, new.clone().zip(films));
        self.members += 1;
        self.reordered();
        new
    }

    pub fn remove(&mut self, ids: &[Id]) {
        let gone: HashSet<Id> = ids.iter().copied().filter(|id| self.index_of(*id).is_some()).collect();
        if gone.is_empty() {
            return;
        }
        let after = |id: Id| {
            let behind = self.index_of(id).map_or(&[][..], |at| &self.films[at..]);
            behind.iter().map(|(id, _)| *id).find(|id| !gone.contains(id))
        };
        self.present = match self.present {
            Present::Film(id) | Present::Before(Some(id)) if gone.contains(&id) => Present::Before(after(id)),
            present => present,
        };
        self.films.retain(|(id, film)| {
            if !gone.contains(id) {
                return true;
            }
            self.places[*id as usize] = GONE;
            self.length_ns -= film.length_ns.unwrap_or(0) as i128;
            self.without_length -= film.length_ns.is_none() as usize;
            let key = film.place.key();
            if let Some(same) = self.of_file.get_mut(&key) {
                same.retain(|known| known != id);
                if same.is_empty() {
                    self.of_file.remove(&key);
                }
            }
            false
        });
        self.failed.retain(|id| !gone.contains(id));
        if let Some(mixed) = &mut self.mixed {
            mixed.forget(&gone);
        }
        self.members += 1;
        self.reordered();
    }

    /// The films stand in other places than before.
    fn reordered(&mut self) {
        for (place, (id, _)) in (0..).zip(&self.films) {
            self.places[*id as usize] = place;
        }
        self.edition += 1;
    }

    /// Put films, in the order they have, before the one that is at `at` now.
    pub fn move_to(&mut self, ids: &[Id], at: usize) {
        let at = at.min(self.films.len());
        let moves: HashSet<Id> = ids.iter().copied().collect();
        let stay = self.films[..at].iter().filter(|(id, _)| !moves.contains(id)).count();
        let (moved, mut rest): (Vec<_>, Vec<_>) =
            self.films.drain(..).partition(|(id, _)| moves.contains(id));
        rest.splice(stay..stay, moved);
        self.films = rest;
        self.reordered();
    }

    /// Put films, in the order they have, directly behind the one that plays.
    pub fn play_next(&mut self, ids: &[Id]) {
        let mut ids: Vec<Id> = ids.iter().copied().filter(|id| self.present() != Some(*id)).collect();
        ids.sort_by_cached_key(|id| self.index_of(*id));
        let Some(first) = ids.first() else { return };
        let servers: Vec<String> = ids.iter().filter_map(|id| self.get(*id)?.server()).collect();
        self.choose_computers(servers);
        self.move_to(&ids, self.behind_present());
        if let Some(mixed) = &mut self.mixed {
            mixed.put_first(&ids);
        }
        if matches!(self.present, Present::Before(_)) {
            self.present = Present::Before(Some(*first));
        }
    }

    pub fn sort(&mut self, by: SortBy) {
        let place = |film: &Film| AsInExplorer::new(film.place.text());
        match by {
            SortBy::Name => {
                self.films.sort_by_cached_key(|(_, film)| (AsInExplorer::new(film.name()), place(film)));
            }
            SortBy::Folder => self.films.sort_by_cached_key(|(_, film)| place(film)),
            SortBy::Date => self.films.sort_by_cached_key(|(_, film)| (film.changed, place(film))),
            // Without a length a film goes to the end.
            SortBy::Length => {
                self.films.sort_by_cached_key(|(_, film)| (film.length_ns.unwrap_or(i64::MAX), place(film)));
            }
        }
        self.reordered();
    }

    pub fn reverse(&mut self) {
        self.films.reverse();
        self.reordered();
    }

    pub fn mix_list(&mut self) {
        self.dice.mix(&mut self.films);
        self.reordered();
    }

    // What plays.

    pub fn is_mixed(&self) -> bool {
        self.mixed.is_some()
    }

    /// Play in an order of its own, in which every film comes once and the present one first, or in that of the list.
    pub fn set_mixed(&mut self, on: bool) {
        self.mixed = on.then(|| {
            let mut mixed = Mixed::default();
            let present = self.present();
            let rest: Vec<Id> =
                self.films.iter().map(|(id, _)| *id).filter(|id| Some(*id) != present).collect();
            mixed.ahead = self.dice.round(rest, None, |_| true);
            mixed
        });
    }

    /// The viewer wants this film. In a mixed order the others still get their turn, and the way back leads to the film
    /// that was left for it.
    pub fn pick(&mut self, id: Id) {
        if self.present == Present::Film(id) {
            return;
        }
        self.leave_present();
        if let Some(mixed) = &mut self.mixed {
            mixed.ahead.retain(|known| *known != id);
        }
        self.present = Present::Film(id);
    }

    /// The list goes to this film next, and nothing of it plays yet.
    pub fn wait_for(&mut self, id: Id) {
        self.present = Present::Before(Some(id));
        if let Some(mixed) = &mut self.mixed {
            mixed.put_first(&[id]);
        }
    }

    /// The viewer has played, opened, dropped or picked something that lies on these.
    pub fn choose_computers(&mut self, names: Vec<String>) {
        self.chosen.extend(names);
    }

    /// The present film opens now, so its computer hears of the viewer. The others from there may follow by themselves.
    pub fn visit(&mut self) -> Option<&Film> {
        let at = self.index_of(self.present()?)?;
        let film = &mut self.films[at].1;
        film.unvisited = false;
        self.chosen.extend(film.server());
        Some(film)
    }

    /// Whether the list goes to a film without being told to. A list from the web can name a computer that waits for
    /// somebody to sign in, and no name tells whether it does, so the viewer goes there first.
    pub fn may_go_to(&self, id: Id) -> bool {
        let is_chosen = |server: String| self.chosen.contains(&server);
        self.get(id).is_some_and(|film| !film.unvisited || film.server().is_none_or(is_chosen))
    }

    /// Note on the way through a mixed list that the present film has played.
    fn leave_present(&mut self) {
        if let (Some(mixed), Present::Film(id)) = (&mut self.mixed, self.present)
            && !self.failed.contains(&id)
        {
            mixed.past.push(id);
        }
    }

    /// The place in the list of what comes after the present film. It is that of the film itself when that one was taken
    /// out, because the others have moved up.
    fn behind_present(&self) -> usize {
        let place = |id: Id| self.index_of(id).unwrap_or(0);
        match self.present {
            Present::Nothing => 0,
            Present::Film(id) => place(id) + 1,
            Present::Before(next) => next.map_or(self.films.len(), place),
        }
    }

    /// What comes after the present film, or before it with the nearest one first, whether the list goes there or not.
    pub fn way(&self, forward: bool) -> Box<dyn Iterator<Item = Id> + '_> {
        let (count, behind) = (self.films.len(), self.behind_present());
        let before = behind - self.present().is_some() as usize;
        let round = self.repeat == Repeat::List;
        let films = |places: Range<usize>| self.films[places].iter().map(|(id, _)| *id);
        match (&self.mixed, forward) {
            (Some(mixed), true) => Box::new(mixed.ahead.iter().copied()),
            (Some(mixed), false) => Box::new(mixed.past.iter().rev().copied()),
            (None, true) => Box::new(films(behind..count).chain(films(0..if round { behind } else { 0 }))),
            (None, false) => {
                let from = if round { before } else { count };
                Box::new(films(0..before).rev().chain(films(from..count).rev()))
            }
        }
    }

    /// The next film in this direction that the viewer has to choose.
    pub fn waiting(&self, forward: bool) -> Option<Id> {
        self.way(forward).find(|id| !self.may_go_to(*id))
    }

    /// Whether there is a film before or after the present one.
    pub fn has_neighbour(&self, offset: i32) -> bool {
        let others = self.films.len() - self.present().is_some() as usize;
        if others == 0 {
            return false;
        }
        let round = self.repeat == Repeat::List;
        match (&self.mixed, offset > 0) {
            (Some(mixed), true) => round || !mixed.ahead.is_empty(),
            (Some(mixed), false) => !mixed.past.is_empty(),
            (None, true) => round || self.behind_present() < self.films.len(),
            (None, false) => round || self.behind_present() > self.present().is_some() as usize,
        }
    }

    /// Go to the next film, or back to the one before. `None` at the ends, unless the list repeats.
    pub fn step(&mut self, offset: i32) -> Option<Id> {
        let round = self.repeat == Repeat::List;
        // Only a film alone comes after itself.
        let is_other = |list: &Playlist, id: Id| list.present() != Some(id) || list.len() == 1;
        let next =
            |list: &Playlist| list.way(offset > 0).find(|id| list.may_go_to(*id) && is_other(list, *id));
        let id = match next(self) {
            Some(id) => id,
            None if round && offset > 0 && self.is_mixed() => {
                let all = self.films.iter().map(|(id, _)| *id).collect();
                let last = self.present().or(self.mixed.as_ref()?.past.last().copied());
                let ahead = self.dice.round(all, last, |_| true);
                self.mixed.as_mut()?.ahead = ahead;
                next(self)?
            }
            None => return None,
        };
        if offset > 0 {
            self.leave_present();
        }
        match (&mut self.mixed, self.present) {
            (Some(mixed), _) if offset > 0 => mixed.ahead.retain(|known| *known != id),
            (Some(mixed), present) => {
                mixed.past.truncate(mixed.past.iter().rposition(|known| *known == id).unwrap_or(0));
                if let Present::Film(id) = present {
                    mixed.ahead.push_front(id);
                }
            }
            _ => {}
        }
        self.present = Present::Film(id);
        Some(id)
    }

    /// The film that follows by itself after the present one. What is missing or did not open is passed over, and so is
    /// what waits for the viewer to go there. When the list repeats, every film has its chance, also the present one.
    pub fn go_on(&mut self) -> Option<Id> {
        let round = self.repeat == Repeat::List;
        let is_there = |id: Id| !self.failed.contains(&id) && self.get(id).is_some_and(|film| !film.missing);
        let good = |id: Id| is_there(id) && self.may_go_to(id);
        let next = match &self.mixed {
            None => self.way(true).find(|id| good(*id))?,
            Some(mixed) => {
                let (mut ahead, mut dice) = (mixed.ahead.clone(), self.dice.clone());
                if round && !ahead.iter().any(|id| good(*id)) {
                    let all = self.films.iter().map(|(id, _)| *id).collect();
                    let last = self.present().or(mixed.past.last().copied());
                    ahead = dice.round(all, last, good);
                }
                let at = ahead.iter().position(|id| good(*id))?;
                let next = ahead[at];
                // What cannot play has had its turn with that, but not what waits for the viewer.
                let waiting: Vec<Id> = ahead.drain(..=at).filter(|id| !self.may_go_to(*id)).collect();
                waiting.into_iter().rev().for_each(|id| ahead.push_front(id));
                self.dice = dice;
                self.leave_present();
                if let Some(mixed) = &mut self.mixed {
                    mixed.ahead = ahead;
                }
                next
            }
        };
        self.present = Present::Film(next);
        Some(next)
    }

    /// The present film did not open.
    pub fn has_failed(&mut self) {
        self.failed.extend(self.present());
    }

    /// The present film is open.
    pub fn has_opened(&mut self) {
        self.failed.clear();
        self.has_played = true;
        if let Some(at) = self.present().and_then(|id| self.index_of(id)) {
            self.films[at].1.missing = false;
        }
    }
}
