//! How a track's words reach a choir that is already playing: whoever
//! keeps the project sends them through a [`WordsFeed`], the choir takes
//! the newest at the start of a block, and the words it had go back to be
//! freed, since the audio thread frees nothing.

use std::sync::Arc;

use daw_core::dispose::{Collector, Retirer, deferred_drop};
use daw_core::queue::{Consumer, Producer, spsc};

use super::Words;

/// How many sets of words can wait for the choir's next block: as many
/// as a note player lets sequences wait, since an edit of a track's notes
/// sends one of each. Whoever sends both holds the notes back while the
/// words are refused.
const WAITING: usize = 8;

/// Sends a track's words to its choir. Made by the choir's
/// [`Device::open_words_feed`](crate::Device::open_words_feed).
#[derive(Debug)]
pub struct WordsFeed {
    tx: Producer<Arc<Words>>,
    garbage: Collector<Arc<Words>>,
}

impl WordsFeed {
    /// The choir sings these from its next block: a written note that has
    /// a word is sung on it, unless its singers have begun the note by
    /// then, which a lyric's consonants make them do a little ahead of
    /// it. Such a note is sung on the new word the next time it plays.
    /// Fails, handing the words back, when the choir has not taken the
    /// last few yet; send them again after its next block.
    ///
    /// Frees what the choir is done with, so that a feed that is sent to
    /// needs no other collecting.
    pub fn send(&mut self, words: Arc<Words>) -> Result<(), Arc<Words>> {
        self.collect_garbage();
        self.tx.push(words)
    }

    /// Frees the words the choir is done with. Call on a timer: the last
    /// words sent are followed by no `send` that would free those before.
    pub fn collect_garbage(&mut self) -> usize {
        self.garbage.collect()
    }
}

/// The choir's end of a [`WordsFeed`].
#[derive(Debug)]
pub(super) struct Inbox {
    rx: Consumer<Arc<Words>>,
    retirer: Retirer<Arc<Words>>,
    /// Words that could not be handed back yet.
    unretired: Option<Arc<Words>>,
}

impl Inbox {
    /// Puts the newest words that were sent in place of `words`, and
    /// returns whether there were any. Frees nothing: while words wait to
    /// be handed back, no more are taken.
    pub fn take(&mut self, words: &mut Arc<Words>) -> bool {
        let mut newer_taken = false;
        loop {
            if let Some(old) = self.unretired.take() {
                self.unretired = self.retirer.retire(old).err();
            }
            if self.unretired.is_some() {
                return newer_taken;
            }
            let Some(newer) = self.rx.pop() else {
                return newer_taken;
            };
            self.unretired = Some(std::mem::replace(words, newer));
            newer_taken = true;
        }
    }
}

/// A feed and the inbox it fills.
pub(super) fn words_feed() -> (WordsFeed, Inbox) {
    let (tx, rx) = spsc(WAITING);
    // All that waited, and what the choir had, can be on their way back.
    let (retirer, garbage) = deferred_drop(WAITING + 2);
    let inbox = Inbox {
        rx,
        retirer,
        unretired: None,
    };
    (WordsFeed { tx, garbage }, inbox)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(ipa: &str) -> Arc<Words> {
        Arc::new(Words::new([(1, ipa)]))
    }

    #[test]
    fn the_newest_words_sent_are_the_ones_taken_and_the_old_come_back() {
        let (mut feed, mut inbox) = words_feed();
        let mut current = words("la");
        let first = current.clone();
        inbox.take(&mut current);
        assert!(Arc::ptr_eq(&current, &first), "nothing was sent");

        let (second, third) = (words("mi"), words("so"));
        feed.send(second.clone()).unwrap();
        feed.send(third.clone()).unwrap();
        inbox.take(&mut current);
        assert!(Arc::ptr_eq(&current, &third));
        // The feed is the only other holder of what the choir let go of,
        // and frees it.
        drop((first.clone(), second.clone()));
        assert_eq!(Arc::strong_count(&first), 2);
        assert_eq!(feed.collect_garbage(), 2);
        assert_eq!(Arc::strong_count(&first), 1);
        assert_eq!(Arc::strong_count(&second), 1);
    }

    #[test]
    fn words_sent_faster_than_they_are_taken_are_refused_not_lost() {
        let (mut feed, mut inbox) = words_feed();
        let mut current = words("la");
        let sent: Vec<_> = (0..WAITING).map(|_| words("mi")).collect();
        for w in &sent {
            feed.send(w.clone()).unwrap();
        }
        let late = words("so");
        let back = feed.send(late.clone()).unwrap_err();
        assert!(Arc::ptr_eq(&back, &late));
        inbox.take(&mut current);
        assert!(Arc::ptr_eq(&current, &sent[WAITING - 1]));
        feed.send(late.clone()).unwrap();
        inbox.take(&mut current);
        assert!(Arc::ptr_eq(&current, &late));
    }

    /// With nobody collecting, the choir keeps what it cannot hand back
    /// and takes no more, so nothing is freed where it plays.
    #[test]
    fn a_choir_whose_old_words_are_not_collected_frees_none_itself() {
        let (mut feed, mut inbox) = words_feed();
        let mut current = words("la");
        let mut all = vec![current.clone()];
        // `send` collects, so the producer is used directly here.
        for _ in 0..3 {
            for _ in 0..WAITING {
                let w = words("mi");
                all.push(w.clone());
                if feed.tx.push(w).is_err() {
                    all.pop();
                }
            }
            inbox.take(&mut current);
        }
        assert!(all.iter().all(|w| Arc::strong_count(w) == 2));
        assert!(feed.collect_garbage() > 0);
    }
}
