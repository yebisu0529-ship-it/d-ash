// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The line at the top left: what has just changed, what the player waits for, and questions.

use super::actions::PowerAction;
use super::choices::Setting;
use super::layout::{self, MARGIN, TOAST_TEXT, spans_width};
use super::scene::{Measure, Point, Rect, Span};
use super::{Effect, Ui, words};
use crate::time::{MS, SECOND};

const TOAST_TIME: i64 = 1200 * MS;
pub(super) const NAME_TIME: i64 = 2 * SECOND;
/// Waiting for data shows only when it lasts longer than this.
const WAITING_SHOWN: i64 = 500 * MS;
/// A question that nobody answers goes away.
const QUESTION_TIME: i64 = 20 * SECOND;
const WORD_GAP: f32 = 26.0;

#[derive(Clone, Debug)]
pub(super) struct Toast {
    pub spans: Vec<Span>,
    pub until: i64,
    /// A click shows the exported file in its folder.
    pub opens_folder: bool,
    /// A sentence says what to do at its end. Where it does not fit into the line it goes on below, unlike a name.
    pub is_sentence: bool,
}

/// Something that waits for an answer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Question {
    /// Whether the film goes into the recycle bin.
    Recycle,
    /// What Windows is going to do at this time, unless somebody is there.
    Power { action: PowerAction, at: i64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Answer {
    Yes,
    No,
}

/// Where a question and its answers stand.
pub(super) struct QuestionPlaces {
    pub text: Rect,
    pub answers: Vec<(Answer, &'static str, Rect)>,
}

impl Ui {
    /// Say something for a while. It replaces what was said before.
    pub(super) fn show(&mut self, spans: Vec<Span>, time: i64) -> &mut Toast {
        self.toast.insert(Toast { spans, until: self.now + time, opens_folder: false, is_sentence: false })
    }

    /// Say what has changed, unless the viewer wants no words on the picture.
    pub(super) fn say_spans(&mut self, spans: Vec<Span>) {
        if self.choices.is(Setting::Toasts) {
            self.show(spans, TOAST_TIME);
        }
    }

    pub(super) fn say(&mut self, name: &str, now: &str) {
        self.say_spans(words::setting(name, now));
    }

    /// Say something that the viewer has to know in any case.
    pub(super) fn tell(&mut self, spans: Vec<Span>) {
        self.show(spans, TOAST_TIME);
    }

    pub(super) fn notice(&mut self, text: impl Into<String>) {
        self.explain(text, TOAST_TIME);
    }

    pub(super) fn explain(&mut self, sentence: impl Into<String>, time: i64) {
        self.show(words::notice(sentence), time).is_sentence = true;
    }

    pub(super) fn say_setting(&mut self, setting: Setting) {
        let value = self.choices.write(setting);
        self.say(setting.row().said, &value);
    }

    /// Whether data for the film has been missing long enough to say so.
    pub(super) fn waits(&self) -> bool {
        self.waiting_since.is_some_and(|since| self.now - since >= WAITING_SHOWN)
    }

    /// When the line at the top changes by itself.
    pub(super) fn next_message_change(&self) -> Option<i64> {
        // The seconds count down.
        let countdown = self.countdown().map(|(_, at)| at - (at - self.now - 1).max(0) / SECOND * SECOND);
        let toast = self.toast.as_ref().map(|toast| toast.until);
        let waiting = self.waiting_since.map(|since| since + WAITING_SHOWN);
        [countdown, self.asks_recycle, toast, waiting].into_iter().flatten().min()
    }

    // Questions.

    pub(super) fn question(&self) -> Option<Question> {
        let countdown = self.countdown().map(|(action, at)| Question::Power { action, at });
        countdown.or(self.asks_recycle.map(|_| Question::Recycle))
    }

    pub(super) fn ask_recycle(&mut self) {
        self.asks_recycle = Some(self.now + QUESTION_TIME);
    }

    /// What is asked, as text.
    pub(super) fn question_text(&self) -> Option<Vec<Span>> {
        Some(match self.question()? {
            Question::Recycle => {
                let name = self.film.as_ref().map(|film| film.place.name()).unwrap_or_default();
                words::notice(format!("{} をごみ箱に入れますか", words::shortened(&name, 40)))
            }
            Question::Power { action, at } => {
                let seconds = (at - self.now + SECOND - 1) / SECOND;
                words::notice(words::power_soon(action, seconds.max(0)))
            }
        })
    }

    pub(super) fn question_places(&self) -> Option<QuestionPlaces> {
        let text = self.question_text()?;
        let answers: &[(Answer, &str)] = match self.question()? {
            Question::Recycle => &[(Answer::Yes, "入れる"), (Answer::No, words::STOP)],
            Question::Power { .. } => &[(Answer::No, words::STOP)],
        };
        let width = |text: &str| self.measure.text_width(text, TOAST_TEXT);
        let words_width: f32 = answers.iter().map(|(_, word)| width(word) + WORD_GAP).sum();
        let room = (self.right_end() - MARGIN - words_width).max(40.0);
        let text = Rect::new(MARGIN, MARGIN, spans_width(&text, TOAST_TEXT, &*self.measure).min(room), 18.0);
        let mut x = text.x1;
        let place = |(answer, word): &(Answer, &'static str)| {
            x += WORD_GAP;
            let rect = Rect::new(x, text.y0, width(word), text.h());
            x = rect.x1;
            (*answer, *word, rect)
        };
        Some(QuestionPlaces { text, answers: answers.iter().map(place).collect() })
    }

    /// Where the line at the top left has to end.
    pub(super) fn right_end(&self) -> f32 {
        let works = self.works().into_iter().map(|(.., place)| place.x0 - 28.0);
        works.chain(self.panel_edge()).fold(self.size.w - MARGIN, f32::min)
    }

    /// The answer under a point.
    pub(super) fn answer_at(&self, at: Point) -> Option<Answer> {
        let places = self.question_places()?;
        let hit = places.answers.iter().find(|(.., rect)| layout::reach(*rect).contains(at));
        hit.map(|(answer, ..)| *answer)
    }

    /// A press while something is asked. `false` when it was no answer.
    pub(super) fn press_question(&mut self, at: Point, out: &mut Vec<Effect>) -> bool {
        let answer = self.answer_at(at);
        if let Some(answer) = answer {
            self.answer(answer, out);
        }
        answer.is_some()
    }

    /// Whether the film goes into the bin. Every key and every press says no to the countdown.
    pub(super) fn answer(&mut self, answer: Answer, out: &mut Vec<Effect>) {
        if self.asks_recycle.take().is_some() && answer == Answer::Yes {
            self.recycle(out);
        }
    }

    pub(super) fn expire_messages(&mut self) {
        let now = self.now;
        self.toast.take_if(|toast| toast.until <= now);
        self.asks_recycle.take_if(|until| *until <= now);
    }
}

/// The place of one line at the top left. Longer text ends in an ellipsis before it runs into what is at the right.
pub(super) fn toast_place(spans: &[Span], end: f32, measure: &dyn Measure) -> Rect {
    let width = spans_width(spans, TOAST_TEXT, measure);
    Rect::new(MARGIN, MARGIN, width.min((end - MARGIN).max(40.0)), 18.0)
}
